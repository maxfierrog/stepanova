//! # Map Module
//!
//! The spaces of a library as an interactive bubble shows them: each a folder
//! with its name, how many documents are in it, and the titles of a few of
//! those that go there, below the one it is in and joined to it by a line. The
//! pages of a space divided otherwise are drawn below all of them, and a mark
//! says whose they are, so that all a tap changes is on the one map: those of
//! the library itself on the line that all of its spaces are on, for as long
//! as no other's take their place. Of two
//! ways things can be it is one map, too: what there is stands out, and what
//! there is not is dashed, before the tap and after it. Of a large library only
//! what changes shows, with what that is in. More than a few documents, or the
//! pages of more than one space, would hide the map: how many go to a space is
//! marked on it, then, and what goes to the one looked into is beside the map.
//! If a map of all is too wide for that, one looked into has the map begin at
//! it, or at one around it, where home was, and a tap leads back out.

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
use crate::bubble::fold::Load;
use crate::bubble::fold::Passage;
use crate::bubble::fold::Peek;
use crate::bubble::fold::ROW;
use crate::bubble::fold::Side;
use crate::bubble::fold::more;
use crate::bubble::laid::FINE;
use crate::bubble::laid::LINE;
use crate::bubble::laid::Lit;
use crate::bubble::laid::REGULAR;
use crate::bubble::laid::span;
use crate::bubble::object::Kit;
use crate::bubble::object::Object;
use crate::icon::Icon;
use crate::scene::Align;
use crate::scene::Look;
use crate::token::ICON_DEFAULT;
use crate::token::LINE_DEFAULT;
use crate::token::STROKE_DEFAULT;
use crate::token::TEXT_SECONDARY;
use crate::token::Type;

/* CONSTANTS */

/// All sizes are in ems.
///
/// How far a space is from what is above it.
const APART: f32 = ROW - TALL;
/// The gap from a name to how many documents there are, and to a mark.
const COUNT: f32 = 0.5;
/// How many spaces show at most, but for those a tap changes.
const MOST: usize = 10;
/// How many rows it has at least where there is as much to look into, so that
/// enough of that shows.
const ROWS: usize = 8;
/// Up to how many documents in all have their titles shown, each below the
/// space it goes to.
const FEW: usize = 4;
/// How wide what goes into a space is at most, beside the map, and up to how
/// wide the map gives way to it for none of it to be cut; the gap to it there,
/// and the ones to the line above the pages and from that to them.
const WIDE: f32 = 32.0;
const CUT: f32 = 26.0;
const BESIDE: f32 = 2.4;
const BELOW: f32 = 1.0;
/// How far above a page the line to it ends, as one within the page may go on
/// from there.
const NEAR: f32 = 0.3;
/// How large the arrow of the way back out is.
const ICON: f32 = 1.3;
/// More room than any map takes.
const VAST: f32 = 1e6;

/* TYPE ALIASES */

/// A title, and whether what it names is there.
type Titled<'a> = (&'a str, Lit);

/// Where a mark ends, and in which row it is.
type End = ((f32, f32), usize);

/// A space, and how far along the line to its pages goes down.
type Stem = (u16, f32);

/// The rows of a map, and how many spaces have none on it.
type Rows<'a> = (Vec<Row<'a>>, usize);

/* STRUCTURES */

/// What there is to draw: `ways` are all the ways things can be, `now` the one
/// they are in, `drawn` those on the map, and `moving` the documents known, by
/// title, that are not in the same space in all of them. All of it stands out
/// as `lit` does, if that says how; `peek` is the space looked into.
struct Map<'a> {
    titles: &'a BTreeMap<DocID, String>,
    moving: Vec<(&'a str, DocID)>,
    home: &'a [&'a [Page]],
    divided: BTreeSet<u16>,
    seated: BTreeSet<u16>,
    ways: Vec<&'a Spaces>,
    drawn: &'a [usize],
    now: Option<usize>,
    lit: Option<Lit>,
    peek: Peek,
}

/// A space on the map, `depth` spaces from home, as it is in the ways `of`.
/// One that a tap moves is on it twice, and `ends` where it is moved to.
struct Row<'a> {
    titles: Vec<Titled<'a>>,
    divided: bool,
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
        let home = kit.home;
        let own = home
            .windows(2)
            .any(|two| two[0] != two[1]);
        let divided = own.then_some(HOME);
        Some(Map {
            divided: Spaces::divided(&ways)
                .into_iter()
                .chain(divided)
                .collect(),
            seated: Spaces::seated(&ways),
            titles: kit.titles,
            now: told.now,
            peek: kit.peek,
            lit: None,
            moving,
            drawn,
            home,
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
        let ends = self
            .drawn
            .last()
            .is_none_or(|end| {
                of.contains(end) || self.ways[*end].get(id).is_none()
            });
        Row {
            divided: self.parted(id),
            titles: self.titled(id, &of),
            count: count.unwrap_or_default(),
            name: way.name(id),
            lit: self.lit(&of),
            depth,
            ends,
            id,
        }
    }

    /// Whether the space `id` is there in the last of the ways drawn, and
    /// divided otherwise than in another.
    fn parted(&self, id: u16) -> bool {
        let last = self.drawn.last();
        let there = |way: &usize| self.ways[*way].get(id).is_some();
        let there = id == HOME || last.is_some_and(there);
        there && self.divided.contains(&id)
    }

    /// The pages of the space `id` that are not the same in all ways: as they
    /// are in both of two, side by side, or in the one drawn.
    fn leaves(&self, id: u16, (room, em): (f32, f32)) -> (Object, Vec<f32>) {
        let pages = |way: usize| match self.ways[way].get(id) {
            _ if id == HOME => self
                .home
                .get(way)
                .map(|pages| pages.to_vec())
                .unwrap_or_default(),
            Some(space) if space.pages.is_empty() => vec![Page::default()],
            Some(space) => space.pages.clone(),
            None => Vec::new(),
        };
        let last = self.drawn.last().copied();
        let is = last.unwrap_or_default();
        let other = (0..self.ways.len()).find(|way| pages(*way) != pages(is));
        let was = other.unwrap_or(is);
        let lit = |way| {
            self.drawn
                .contains(&way)
                .then(|| self.lit(&[way]))
        };
        let (before, after) = (pages(was), pages(is));
        let ways = [(&before[..], lit(was)), (&after[..], lit(is))];
        Object::divided(ways, (room, em))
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
        self.seated.contains(&row.id) || row.divided || !row.titles.is_empty()
    }

    /// Those of `rows` that show, and how many do not: only what a tap changes,
    /// and what that is in, if there are `many`.
    fn few(&self, rows: Vec<Row<'a>>, many: bool) -> Rows<'a> {
        if !many {
            return (rows, 0);
        }
        let count = rows.len();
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
            (at != HOME).then(|| format!("from {}", called(was, at)))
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
            (!stays).then(|| format!("to {}", called(is, at)))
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
        let load = Load {
            come: match before {
                false => self.come(row.id, way),
                true => Vec::new(),
            },
            gone: self.gone(row.id, before),
            lit: self.lit(&[way]),
            held: Vec::new(),
            divided: row.divided,
            id: row.id,
        };
        if !load.come.is_empty() || !load.gone.is_empty() {
            return Some(load);
        }
        load.divided.then(|| Load {
            held: self.within(row.id, way),
            ..load
        })
    }

    /// The documents in the space `id` or deeper in the way `way`, by title.
    fn within(&self, id: u16, way: usize) -> Vec<Passage<'a>> {
        let way = self.ways[way];
        let below: BTreeSet<u16> = way.below(id).into_iter().collect();
        let mut titles: Vec<Passage> = self
            .titles
            .iter()
            .filter(|(doc, _)| below.contains(&way.at(doc)))
            .map(|(_, title)| (title.as_str(), None))
            .collect();
        titles.sort_by_key(|(title, _)| title.to_lowercase());
        titles
    }

    /// What a tap brings to each of the spaces of `rows`, if that is more
    /// than the map has room for, or the pages of any are divided otherwise:
    /// the library itself last if nothing comes to it or leaves it.
    fn folded(&self, rows: &[Row<'a>]) -> Vec<Load<'a>> {
        let divided = rows
            .iter()
            .any(|row| row.ends && row.divided);
        let many = self.moving.len() > FEW || divided;
        let mut loads: Vec<Load> = rows
            .iter()
            .filter(|row| many && row.ends)
            .filter_map(|row| self.load(row))
            .collect();
        loads.sort_by_key(|load| load.id == HOME && !load.moves());
        loads
    }

    /// How many documents are in each space in the last of the ways drawn.
    fn held(&self) -> BTreeMap<u16, usize> {
        let docs = self.titles.keys().copied();
        self.drawn
            .last()
            .map(|way| self.ways[*way].counts(docs))
            .unwrap_or_default()
    }

    /// All of it, `em` pixels to the em, in a room `room` wide: the spaces, and
    /// below them the pages of the one looked into, which branch off the line
    /// that what goes to it does, or else those of the library itself, off the
    /// line its spaces do. There is as much room for those of any other, so
    /// that nothing below it moves as that is looked into.
    fn object(&self, (room, em): (f32, f32)) -> Object {
        let rows = self.rows(HOME, self.drawn.to_vec(), 0);
        let loads = self.folded(&rows);
        let roomy = loads.is_empty() || self.roomy(&rows, &loads, (room, em));
        let many = rows.len() > MOST || !roomy;
        let rows = self.few(rows, many);
        if loads.is_empty() {
            return self.listed(rows, (room, em));
        }
        let mut leaves: BTreeMap<u16, (Object, Vec<f32>)> = loads
            .iter()
            .filter(|load| load.divided)
            .map(|load| (load.id, self.leaves(load.id, (room, em))))
            .collect();
        let (map, [seen, home]) = self.split((rows, many), &loads, (room, em));
        let top = map.laid.height;
        let mut object = Object::sized(room, top);
        let left = object.middle(map, 0.0);
        let deep = leaves
            .values()
            .map(|(own, _)| own.laid.height)
            .fold(0.0, f32::max);
        if deep == 0.0 {
            return object;
        }
        let along = top + BELOW * em;
        let below = along + BELOW * em;
        let own = [seen, home]
            .into_iter()
            .flatten()
            .find_map(|(id, line)| Some((leaves.remove(&id)?, line)));
        if let Some(((own, middles), line)) = own {
            let aside = object.middle(own, below);
            let ends = middles.iter().map(|at| aside + at);
            let foot = below - NEAR * em;
            object.fall(ends.collect(), (left + line, along, foot));
        }
        object.laid.height = below + deep;
        object
    }

    /// The map of `rows`, `left` more having none, with the titles of what
    /// goes to each space below that.
    fn listed(&self, (rows, left): Rows, (room, em): (f32, f32)) -> Object {
        let mut object = Object::sized(0.0, 0.0);
        let mut branches = Branches::new(em);
        rows.iter().for_each(|row| {
            let gap = if row.id == HOME { 0.0 } else { APART * em };
            let y = object.laid.height + gap;
            let place = (row.id, (row.depth, y));
            let x = branches.add(&mut object.laid, place, row.lit);
            object.told(row, (x, y, room), em);
        });
        if left > 0 {
            let y = object.laid.height + APART * em;
            object.rest(left, (y, room), em);
        }
        object.wide = object.laid.reach().min(room);
        object
    }

    /// How wide the spaces of `rows` are with what marks `loads`.
    fn reach(&self, rows: &[Row], loads: &[Load], em: f32) -> f32 {
        let (alone, _) = self.tree(rows, loads, (None, 0.0), (VAST, em));
        alone.laid.reach()
    }

    /// Whether a room `room` wide has all of `rows` and beside them what goes
    /// to one of the spaces of `loads`.
    fn roomy(
        &self,
        rows: &[Row],
        loads: &[Load],
        (room, em): (f32, f32),
    ) -> bool {
        let count = rows.len().max(least(loads));
        let whole = self.reach(rows, loads, em);
        loads
            .iter()
            .any(|load| whole + beside(load, (count, em)) <= room)
    }

    /// Which of `loads` is looked into: what a tap says, or else the first for
    /// which all of the map is `roomy`, or, at first, the first for which it
    /// can begin deeper, none of the map being left if it is `lone`.
    fn seen<'b>(
        &self,
        loads: &'b [Load<'a>],
        roomy: impl Fn(&Load) -> bool,
        lone: impl Fn(&Load) -> bool,
    ) -> Option<&'b Load<'a>> {
        let find =
            |of: &dyn Fn(&Load) -> bool| loads.iter().find(|load| of(load));
        let first = self.peek == Peek::First;
        find(&|load| self.peek == load.peek())
            .or_else(|| find(&roomy))
            .or_else(|| find(&|load| first && !lone(load)))
    }

    /// The map of `rows`, only those of `many` that change, with how much of
    /// `loads` goes to a space marked on it, next to how many documents it has
    /// with them, if there are others, and what goes to the one looked into
    /// beside it, branching
    /// off its mark; and which that is, and the library itself, if the map
    /// begins there, each with where the line to its pages is. If there is no
    /// room for that beside the map of all, the map begins at that space, or
    /// at the first around it that leaves room.
    fn split(
        &self,
        (rows, many): (Rows<'a>, bool),
        loads: &[Load<'a>],
        (room, em): (f32, f32),
    ) -> (Object, [Option<Stem>; 2]) {
        let count = tall(&rows, loads);
        let need = |load: &Load| beside(load, (count, em));
        let reach = |rows: &[Row]| self.reach(rows, loads, em);
        let fits = |rows: &[Row], load: &Load| reach(rows) + need(load) <= room;
        let whole = reach(&rows.0);
        let roomy = |load: &Load| whole + need(load) <= room;
        let lone = |load: &Load| !fits(&self.only(load.id), load);
        let seen = self.seen(loads, roomy, lone);
        let deep = seen.is_some_and(|load| !roomy(load));
        let still = loads.iter().all(roomy);
        let top = if still { 0.0 } else { ROW * em };
        let tall = top + (count as f32 * ROW - APART) * em;
        let alone = deep && seen.is_some_and(lone);
        let need = seen.map_or(0.0, need);
        let (rows, left) = match seen {
            Some(load) if deep => {
                let fits = |rows: &[Row]| fits(rows, load);
                self.deeper(load.id, many, fits)
            },
            _ => rows,
        };
        let free = if alone { room } else { room - need };
        let mark = (seen.map(|load| load.id), top);
        let (mut object, from) = self.tree(&rows, loads, mark, (free, em));
        if left > 0 {
            let y = top + rows.len() as f32 * ROW * em;
            object.rest(left, (y, free), em);
        }
        if deep {
            object.out(self.ways[0].name(HOME), (room, em));
        }
        let seen = seen.map(|load| {
            let foot =
                (load.divided && load.id != HOME).then_some(tall + BELOW * em);
            let place = (from, top, count);
            let line = object.branch(load, (alone, place, foot), (room, em));
            (load.id, line)
        });
        let own = loads
            .iter()
            .any(|load| load.id == HOME && load.divided);
        let first = rows.first().map(|row| row.id);
        let hidden = seen
            .filter(|(id, _)| *id != HOME && self.parted(*id))
            .is_some();
        let home = (own && !hidden && first == Some(HOME)).then(|| {
            let (x, down) = branch::foot(em);
            let foot = tall + BELOW * em;
            let line = (x, top + down, STROKE_DEFAULT, foot - top - down);
            object
                .laid
                .put(Look::fill(LINE_DEFAULT, 0.0), line);
            (HOME, x)
        });
        object.laid.height = tall;
        object.wide = object.laid.reach().min(room);
        (object, [seen.filter(|(id, _)| *id != HOME), home])
    }

    /// The rows of a map that begins at the space `id`, of `many` only those
    /// that change.
    fn from(&self, id: u16, many: bool) -> Rows<'a> {
        let there =
            |way: &usize| id == HOME || self.ways[*way].get(id).is_some();
        let of = self.drawn.iter().copied();
        let of = of.filter(there).collect();
        self.few(self.rows(id, of, 0), many)
    }

    /// The row of the space `id` alone.
    fn only(&self, id: u16) -> Vec<Row<'a>> {
        let (mut rows, _) = self.from(id, false);
        rows.truncate(1);
        rows
    }

    /// The rows of a map that begins at the farthest around the space `id` that
    /// `fits`, or at that, of `many` only those that change; or, if none does,
    /// the row of the space alone.
    fn deeper(
        &self,
        id: u16,
        many: bool,
        fits: impl Fn(&[Row]) -> bool,
    ) -> Rows<'a> {
        let there = |way: &&usize| self.ways[**way].get(id).is_some();
        let way = self
            .drawn
            .iter()
            .rfind(there)
            .map(|way| self.ways[*way].path(id))
            .unwrap_or_default();
        way.into_iter()
            .filter(|id| *id != HOME)
            .map(|id| self.from(id, many))
            .find(|(rows, _)| fits(rows))
            .unwrap_or_else(|| (self.only(id), 0))
    }

    /// The spaces of `rows` from `top` down in a room `room` wide, each of
    /// `loads` marked on its own, that of the space `seen` as looked into:
    /// where its mark ends, and in which row it is.
    fn tree(
        &self,
        rows: &[Row],
        loads: &[Load],
        (seen, top): (Option<u16>, f32),
        (room, em): (f32, f32),
    ) -> (Object, End) {
        let held = self.held();
        let tall = TALL * em;
        let mut object = Object::sized(0.0, 0.0);
        let mut branches = Branches::new(em);
        let mut from = ((0.0, 0.0), 0);
        rows.iter()
            .enumerate()
            .for_each(|(n, row)| {
                let y = top + n as f32 * ROW * em;
                let load = loads
                    .iter()
                    .find(|load| row.ends && load.id == row.id);
                let count = held
                    .get(&row.id)
                    .filter(|_| row.ends)
                    .copied()
                    .filter(|count| load.is_none_or(|load| !load.fills(*count)))
                    .unwrap_or_default();
                let place = (row.id, (row.depth, y));
                let x = branches.add(&mut object.laid, place, row.lit);
                let side = load.map_or(0.0, |load| load.wide(em) + COUNT * em);
                let foot = object.name((row, count), (x, y, room - side), em)
                    + COUNT * em;
                let Some(load) = load else {
                    return;
                };
                let own = seen == Some(load.id);
                load.mark(&mut object.laid, (foot, y, tall), (own, em));
                let end = foot + load.wide(em);
                let near = APART / 2.0 * em;
                let left = x - TALL * em;
                let frame = (left, y - near, end - left, tall + 2.0 * near);
                let peek = (!own).then(|| (frame, load.peek()));
                object.laid.peeks.extend(peek);
                if own {
                    from = ((end, y + tall / 2.0), n);
                }
            });
        (object, from)
    }
}

/// What the space `id` of `way` is called where the others do not show: with
/// the name of the one around it, if another has the same name.
fn called(way: &Spaces, id: u16) -> String {
    let name = way.name(id);
    let same = way
        .below(HOME)
        .into_iter()
        .filter(|other| way.name(*other) == name);
    match (way.around(id), same.count()) {
        (_, 0 | 1) | (HOME, _) => name.to_owned(),
        (around, _) => format!("{} / {name}", way.name(around)),
    }
}

/// How many rows a map has at least for enough of `loads` to show: of those
/// something comes to or leaves, if there are any.
fn least(loads: &[Load]) -> usize {
    let some = loads.iter().any(Load::moves);
    let most = loads
        .iter()
        .filter(|load| !some || load.moves())
        .map(Load::count)
        .max();
    most.unwrap_or_default().min(ROWS)
}

/// How many rows a map of `rows` has that shows some of `loads`.
fn tall((rows, left): &Rows, loads: &[Load]) -> usize {
    (rows.len() + usize::from(*left > 0)).max(least(loads))
}

/// How wide what goes into the space of `load` is beside a map of `count` rows,
/// with the gap to it.
fn beside(load: &Load, (count, em): (usize, f32)) -> f32 {
    BESIDE * em
        + load
            .across((count, em))
            .min(CUT * em)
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
    /// in a room `room` wide.
    fn told(&mut self, row: &Row, (left, y, room): (f32, f32, f32), em: f32) {
        self.name((row, row.count), (left, y, room), em);
        let kind = Type::new(FINE * em, REGULAR);
        self.laid.height = y + TALL * em;
        row.titles
            .iter()
            .for_each(|(title, lit)| {
                let hand = (kind, lit.tone(), Align::Start);
                let foot = self.laid.height;
                self.laid.height =
                    self.laid
                        .say(title, (hand, 1), (left, foot, room - left));
            });
    }

    /// Adds `own` in the middle of this, `top` down: how far to the right.
    fn middle(&mut self, own: Object, top: f32) -> f32 {
        let left = ((self.wide - own.wide) / 2.0).max(0.0);
        self.laid
            .add(own.laid, (left, top));
        left
    }

    /// Adds the lines from the one that ends at (`x`, `along`) across to over
    /// each of `ends`, and from there down to `below`.
    fn fall(&mut self, ends: Vec<f32>, (x, along, below): (f32, f32, f32)) {
        let thick = STROKE_DEFAULT;
        let (left, right) = ends
            .iter()
            .fold((x, x), |(left, right), end| {
                (left.min(*end), right.max(*end))
            });
        let line = Look::fill(LINE_DEFAULT, 0.0);
        let across = (left, along, right - left + thick, thick);
        self.laid.put(line.clone(), across);
        ends.into_iter().for_each(|end| {
            let down = (end, along, thick, below - along);
            self.laid.put(line.clone(), down);
        });
    }

    /// Adds what goes into the space of `load`, from `top` down to the last of
    /// `count` rows: beside the map, from the mark that is `from` there, or, if
    /// it is `alone`, below that space, where those within it would be. Where
    /// the line it branches off is, which goes on down to `foot`, if given.
    fn branch(
        &mut self,
        load: &Load,
        (alone, (from, top, count), foot): (
            bool,
            (End, f32, usize),
            Option<f32>,
        ),
        (room, em): (f32, f32),
    ) -> f32 {
        let (under, down) = branch::foot(em);
        let across = self.laid.reach() + BESIDE * em;
        let (x, row, from) = match alone {
            true => (under, 1, ((under, top + down), 0)),
            false => (across, 0, from),
        };
        let side = Side {
            wide: (room - x).min(WIDE * em),
            rows: count - row,
            em,
        };
        let y = top + row as f32 * ROW * em;
        side.show(&mut self.laid, load, ((x, y), from), foot);
        x
    }

    /// Says at `y` that `left` spaces more do not show.
    fn rest(&mut self, left: usize, (y, room): (f32, f32), em: f32) {
        let x = branch::name(1, em);
        more(&mut self.laid, left, ((x, y, room - x), em));
        self.laid.height = y + TALL * em;
    }

    /// Adds the way back to the map of all, above one that begins deeper: what
    /// that begins at, called `home`.
    fn out(&mut self, home: &str, (room, em): (f32, f32)) {
        let x = branch::name(0, em);
        let size = ICON * em;
        let (left, down) = (
            (branch::FOLDER * em - size) / 2.0,
            (TALL * em - size) / 2.0,
        );
        let look = Look::Icon {
            color: ICON_DEFAULT,
            icon: Icon::Left,
        };
        self.laid
            .put(look, (left, down, size, size));
        let hand = (
            Type::new(em, REGULAR),
            TEXT_SECONDARY,
            Align::Start,
        );
        let top = (TALL - LINE) / 2.0 * em;
        self.laid
            .say(home, (hand, 1), (x, top, room - x));
        let end = x + span(home, hand.0);
        let near = APART / 2.0 * em;
        let frame = (0.0, -near, end, TALL * em + 2.0 * near);
        self.laid
            .peeks
            .push((frame, Peek::All));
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
    use stepanova_core::shelves::Section;
    use stepanova_core::shelves::Shelves;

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

    /// The map of `told`, documents 1 to 12 being known: of one state of it,
    /// or of both, with a space looked into.
    fn drawn(told: &Told, state: Option<usize>, peek: Peek) -> Object {
        within(ROOM, told, (state, peek))
    }

    /// The same in a room `room` wide.
    fn within(
        room: f32,
        told: &Told,
        (state, peek): (Option<usize>, Peek),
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
            home: &[],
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
        words(drawn(told, state, Peek::All))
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
            "Home Space 7 9 Deep 9 Deeper +9 \u{2026}and 19 more"
        );
    }

    /// Water, which ten documents go to, and Sets within Math, which one does
    /// from Math.
    fn water() -> [Spaces; 2] {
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
        [was, is]
    }

    fn peek(space: Option<u16>) -> Peek {
        space.map_or(Peek::First, Peek::Space)
    }

    fn peeks(object: &Object) -> Vec<Peek> {
        let peeks = object.laid.peeks.iter();
        peeks
            .map(|(_, peek)| *peek)
            .collect()
    }

    #[test]
    fn more_documents_than_a_map_holds_are_looked_at_a_space_at_a_time() {
        let [was, is] = water();
        let told = told([&was, &is], 0);
        let look = |state, space| {
            let shown = within(1300.0, &told, (state, peek(space)));
            let (peeks, tall) = (peeks(&shown), shown.laid.height);
            (joined(words(shown)), peeks, tall)
        };
        let map = "Home Math 1 Sets +1 Tides \u{2212}1 Water +10";
        let (first, others, tall) = look(None, None);
        assert_eq!(first, format!("{map} Doc 12 from Math"));
        assert_eq!(others, [4, 5].map(Peek::Space), "the others");
        let (left, ..) = look(None, Some(4));
        assert_eq!(left, format!("{map} Doc 1 to Water"));
        let (next, others, same) = look(None, Some(5));
        let titles = "Doc 1 from Tides Doc 10 Doc 2 Doc 3 Doc 4 Doc 5 Doc 6";
        assert_eq!(next, format!("{map} {titles} \u{2026}and 3 more"));
        assert_eq!(
            (others, same),
            ([3, 4].map(Peek::Space).into(), tall)
        );
        let (before, ..) = look(Some(0), Some(1));
        assert_eq!(
            before,
            "Home \u{2212}9 Math 1 \u{2212}1 Sets Tides 1 \u{2212}1 \
             Doc 12 to Sets"
        );
    }

    #[test]
    fn a_map_too_wide_for_what_is_looked_into_begins_at_that_or_near_it() {
        let mut was = Spaces::default();
        let name = |n| format!("The {n} of all the spaces");
        (1..=6).for_each(|n| was.seat(n, &name(n), n - 1));
        let mut is = was.clone();
        (1..=6).for_each(|n| is.file(doc(n), 5));
        is.file(doc(7), 1);
        let told = told([&was, &is], 0);
        let look = |room, peek| within(room, &told, (None, peek));
        let all = look(900.0, Peek::All);
        assert_eq!(peeks(&all), [1, 5].map(Peek::Space));
        let whole = joined(words(look(900.0, Peek::All)));
        assert!(whole.starts_with("Home") && !whole.contains("Doc"));
        let first = joined(words(look(900.0, Peek::First)));
        assert!(
            first.contains("Doc 7"),
            "a space is looked into: {first}"
        );
        let deep = look(900.0, Peek::Space(5));
        assert_eq!(
            peeks(&deep).last(),
            Some(&Peek::All),
            "and back out"
        );
        assert_eq!(all.laid.height, deep.laid.height, "nothing moves");
        let deep = joined(words(deep));
        assert!(deep.contains(&name(5)) && deep.contains("Doc 6"));
        assert!(!deep.contains(&name(1)), "{deep}");
        let narrow = joined(words(look(600.0, Peek::Space(5))));
        assert!(narrow.contains(&name(5)) && narrow.contains("Doc 6"));
        assert!(!narrow.contains(&name(4)) && !narrow.contains(&name(6)));
    }

    #[test]
    fn what_goes_into_a_space_is_on_the_rows_of_the_map_around_it() {
        let mut was = Spaces::default();
        (1..=9).for_each(|n| was.seat(n, &format!("Space {n}"), HOME));
        let mut is = was.clone();
        (1..=3).for_each(|n| is.file(doc(n), 5));
        (4..=12).for_each(|n| is.file(doc(n), 9));
        let told = told([&was, &is], 0);
        let tops = |space| {
            let peek = Peek::Space(space);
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
        let (five, tall) = tops(5);
        same(
            &five,
            [["Doc 1", "Space 4"], ["Doc 3", "Space 6"]],
        );
        let (nine, still) = tops(9);
        same(
            &nine,
            [["Doc 10", "Space 1"], ["Doc 9", "Space 9"]],
        );
        assert_eq!(tall, still, "nothing moves");
    }

    #[test]
    fn what_goes_into_a_space_that_is_moved_is_told_where_it_ends() {
        let mut was = Spaces::default();
        was.seat(1, "Water", HOME);
        was.seat(2, "Tides", HOME);
        let mut is = was.clone();
        is.seat(2, "Tides", 1);
        (1..=5).for_each(|n| is.file(doc(n), 2));
        let told = told([&was, &is], 0);
        let shown = within(1300.0, &told, (None, Peek::default()));
        assert_eq!(
            joined(words(shown)),
            "Home Tides Water 5 Tides +5 Doc 1 Doc 2 Doc 3 Doc 4 Doc 5"
        );
    }

    #[test]
    fn a_narrow_map_has_only_what_changes_before_it_begins_deeper() {
        let mut was = Spaces::default();
        (1..=6).for_each(|n| {
            was.seat(
                n,
                &format!("A space with quite a long name {n}"),
                HOME,
            );
        });
        was.seat(7, "Water", HOME);
        let mut is = was.clone();
        is.divide(7, vec![Page::default(); 2]);
        let look = |room| {
            let told = told([&was, &is], 0);
            joined(words(within(room, &told, (None, Peek::First))))
        };
        assert!(look(1300.0).contains("long name 6"));
        let narrow = look(500.0);
        assert!(narrow.starts_with("Home Water"), "{narrow}");
        assert!(narrow.contains("and 6 more"), "{narrow}");
    }

    #[test]
    fn a_small_map_is_no_taller_than_what_is_beside_it() {
        let mut was = Spaces::default();
        was.seat(1, "Water", HOME);
        let mut is = was.clone();
        is.divide(1, vec![Page::default(); 2]);
        let tall = |docs| {
            let ways = [&was, &is].map(|way| {
                let mut way = way.clone();
                (1..=docs).for_each(|n| way.file(doc(n), 1));
                way
            });
            let told = told([&ways[0], &ways[1]], 0);
            within(1300.0, &told, (None, Peek::First))
                .laid
                .height
        };
        assert_eq!(tall(1), tall(2), "as the map is");
        assert!(tall(2) < tall(4) && tall(8) == tall(12));
    }

    #[test]
    fn a_space_named_as_another_is_told_with_the_one_around_it() {
        let mut was = Spaces::default();
        was.seat(1, "Papers", HOME);
        let mut is = was.clone();
        is.seat(2, "Rivers", HOME);
        is.seat(3, "2010s", 1);
        is.seat(4, "2010s", 2);
        (1..=5).for_each(|n| was.file(doc(n), 1));
        (1..=5).for_each(|n| is.file(doc(n), 4));
        let shown = within(
            1300.0,
            &told([&was, &is], 0),
            (None, Peek::Space(1)),
        );
        let words = joined(words(shown));
        assert!(
            words.contains("Doc 1 to Rivers / 2010s"),
            "{words}"
        );
    }

    #[test]
    fn the_pages_of_what_is_looked_into_are_below_all_of_it() {
        let [was, mut is] = water();
        let named = |title: &str| {
            Page::upright(Shelves::Section(Section {
                title: title.into(),
                ..Section::default()
            }))
        };
        is.divide(1, vec![named("Proofs")]);
        is.divide(5, vec![named("Rivers"), named("Lakes")]);
        let told = told([&was, &is], 0);
        let look = |space| {
            let shown = within(1300.0, &told, (None, peek(space)));
            let tall = shown.laid.height;
            let items = shown.laid.items.iter();
            let foot = items
                .filter_map(|item| match item {
                    Item::Look(Look::Label { text, .. }, (_, y, _, _))
                        if text.starts_with("Page") =>
                    {
                        Some(*y)
                    },
                    _ => None,
                })
                .fold(0.0, f32::max);
            (joined(words(shown)), foot, tall)
        };
        let (first, foot, tall) = look(None);
        assert!(first.contains("Proofs") && !first.contains("Rivers"));
        assert!(first.ends_with("Page 1"), "{first}");
        let (water, below, same) = look(Some(5));
        assert!(water.contains("Rivers") && water.contains("Lakes"));
        assert!(water.ends_with("Page 2") && foot == below);
        let (sets, _, still) = look(Some(3));
        assert!(!sets.contains("Page") && sets.contains("Doc 12"));
        assert_eq!([same, still], [tall; 2], "nothing moves");
        let falls = |space| {
            let shown = within(1300.0, &told, (None, peek(space)));
            let lines: Vec<(f32, f32)> = shown
                .laid
                .items
                .iter()
                .filter_map(|item| match item {
                    Item::Look(Look::Fill { .. }, (_, y, wide, high))
                        if *wide == STROKE_DEFAULT =>
                    {
                        Some((*y, y + high))
                    },
                    _ => None,
                })
                .collect();
            let (along, below) = lines[lines.len() - 1];
            let from = lines
                .iter()
                .any(|(_, foot)| (along - foot).abs() < 2.0 * STROKE_DEFAULT);
            let to = lines
                .iter()
                .filter(|line| **line == (along, below));
            (from, to.count())
        };
        assert_eq!(
            falls(Some(5)),
            (true, 2),
            "a line goes to each page"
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

        /// Of documents that go anywhere, however many, one of those that go
        /// to a space, and of those that leave it, can be looked at from the
        /// map that shows first, in any room.
        #[test]
        fn what_moves_can_be_looked_into(
            was in spaces(), is in spaces(), room in 450.0..1500.0f32
        ) {
            let moving = Spaces::moving(&[&was, &is]);
            prop_assume!(moving.len() > FEW);
            let told = told([&was, &is], 0);
            let known = |id: DocID| (1..10).any(|n| doc(n) == id);
            let ends = moving
                .into_iter()
                .filter(|id| known(*id))
                .flat_map(|id| {
                    let (from, to) = (was.at(&id), is.at(&id));
                    let deeper = is.path(to).contains(&from);
                    [(!deeper).then_some(from), Some(to)]
                });
            let ends: BTreeSet<u16> = ends
                .flatten()
                .filter(|id| *id == HOME || is.get(*id).is_some())
                .collect();
            ends.into_iter().try_for_each(|space| {
                let into = within(room, &told, (None, Peek::Space(space)));
                let said = joined(words(into));
                prop_assert!(said.contains("Doc "), "{space}: {said}");
                Ok(())
            })?;
        }
    }
}
