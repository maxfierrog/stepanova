//! # Spaces Module
//!
//! The spaces of a library: each is a library in and of itself, with pages of
//! its own, that shows the documents filed in it and in the spaces within it,
//! to any depth. The library is the outermost of them, home. A space is a way
//! to look at documents and no wall between them: a document is where it is
//! filed, or else at home, and nothing it links to knows of that.
//!
//! Which spaces there are, and what is filed in them, is configuration: it is
//! kept, versioned and restored as the rest of that is. A space removed stays
//! as a trace of where it was, as long as anything is in it, so that what it
//! held is in the space around it, and is in it again if it comes back.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::iter::successors;
use std::mem;

use crate::codec::record;
use crate::hash::DocID;
use crate::shelves::Page;
use crate::words::alike;

/* CONSTANTS */

/// The library itself, which all spaces are in.
pub const HOME: u16 = 0;
/// What that is called until it is given another name.
const NAME: &str = "Home";
/// How many letters the name of a space has at most.
pub const LONG: usize = 40;

/* ENUMERATIONS */

/// Something that spaces say.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    /// What is filed where, of a document.
    Filed(DocID),
    /// The pages of a space.
    Pages(u16),
    /// Whether a space is there, what it is called and what it is in.
    Seat(u16),
    /// What the library is called.
    Home,
}

/* API STRUCTURES */

/// The spaces of a library.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Spaces {
    /// The space each document is filed in, but for those at home.
    pub filed: BTreeMap<DocID, u16>,
    /// All of them but home, there or gone, in the order of their ids.
    pub all: Vec<Space>,
    /// What home is called, if not as at first.
    pub home: String,
}

/// A space.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Space {
    /// Its pages, as the person divided them; empty while it has one,
    /// undivided.
    pub pages: Vec<Page>,
    /// Its name.
    pub name: String,
    /// The space it is in.
    pub within: u16,
    /// What it is known by, which no other ever has.
    pub id: u16,
    /// Whether it was removed.
    pub gone: bool,
}

/* IMPLEMENTATIONS */

impl Key {
    /// The space it is of, where `ways` do not say the same of it: of a
    /// document, the last it is filed in.
    fn of(&self, ways: &[&Spaces]) -> u16 {
        match self {
            Key::Pages(id) | Key::Seat(id) => *id,
            Key::Filed(doc) => ways
                .iter()
                .rev()
                .find_map(|way| way.filed.get(doc).copied())
                .unwrap_or(HOME),
            Key::Home => HOME,
        }
    }
}

impl Spaces {
    /// The space `id`, if it is there, and not home.
    pub fn get(&self, id: u16) -> Option<&Space> {
        self.row(id)
            .filter(|space| !space.gone)
    }

    /// The space `id`, there or gone.
    fn row(&self, id: u16) -> Option<&Space> {
        self.all
            .iter()
            .find(|space| space.id == id)
    }

    /// The space `id`, there or gone, made if there is no trace of it.
    fn made(&mut self, id: u16) -> &mut Space {
        let at = self
            .all
            .partition_point(|space| space.id < id);
        let known = self
            .all
            .get(at)
            .is_some_and(|space| space.id == id);
        if !known {
            let space = Space {
                gone: true,
                id,
                ..Space::default()
            };
            self.all.insert(at, space);
        }
        &mut self.all[at]
    }

    /// The space what is in `id` is seen in: that one, or the nearest around
    /// it that is there.
    pub fn near(&self, id: u16) -> u16 {
        successors(Some(id), |id| {
            self.row(*id)
                .map(|space| space.within)
        })
        .take(self.all.len() + 1)
        .find(|id| self.get(*id).is_some())
        .unwrap_or(HOME)
    }

    /// The space around `id`: home, for home itself. Of spaces each in the
    /// next around a ring, as two versions mixed can leave them, the oldest
    /// is at home.
    pub fn around(&self, id: u16) -> u16 {
        let up = |id: &u16| {
            self.get(*id)
                .map(|space| self.near(space.within))
                .filter(|up| *up != HOME)
        };
        let mut ring = successors(up(&id), up).take(self.all.len());
        let closed = ring
            .clone()
            .any(|other| other == id);
        let oldest = ring
            .by_ref()
            .take_while(|other| *other != id)
            .all(|other| id < other);
        match closed && oldest {
            false => up(&id).unwrap_or(HOME),
            true => HOME,
        }
    }

    /// The way from home to `id`, both named.
    pub fn path(&self, id: u16) -> Vec<u16> {
        let up = |id: &u16| (*id != HOME).then(|| self.around(*id));
        let mut path: Vec<u16> = successors(Some(self.near(id)), up)
            .take(self.all.len() + 1)
            .collect();
        path.reverse();
        path
    }

    /// The spaces right within `id`, by name.
    pub fn within(&self, id: u16) -> Vec<&Space> {
        let mut within: Vec<&Space> = self
            .all
            .iter()
            .filter(|space| !space.gone && self.around(space.id) == id)
            .collect();
        within.sort_by_key(|space| space.name.to_lowercase());
        within
    }

    /// `id`, and all the spaces within it, to any depth, each after what it is
    /// in.
    pub fn below(&self, id: u16) -> Vec<u16> {
        let deeper = self
            .within(id)
            .into_iter()
            .flat_map(|space| self.below(space.id));
        [id].into_iter()
            .chain(deeper)
            .collect()
    }

    /// How many of `docs` are in each space, or deeper.
    pub fn counts(
        &self,
        docs: impl Iterator<Item = DocID>,
    ) -> BTreeMap<u16, usize> {
        docs.flat_map(|doc| self.path(self.at(&doc)))
            .fold(BTreeMap::new(), |mut counts, id| {
                *counts.entry(id).or_default() += 1;
                counts
            })
    }

    /// The space `doc` is seen in, of those that are not around another.
    pub fn at(&self, doc: &DocID) -> u16 {
        self.filed
            .get(doc)
            .map_or(HOME, |id| self.near(*id))
    }

    /// What `id` is called.
    pub fn name(&self, id: u16) -> &str {
        match self.get(id) {
            Some(space) => &space.name,
            None if self.home.is_empty() => NAME,
            None => &self.home,
        }
    }

    /// The way to `id`, in words, from the space in home that it is in or is.
    pub fn trail(&self, id: u16) -> String {
        let path = self.path(id);
        let names: Vec<&str> = path
            .iter()
            .skip(usize::from(path.len() > 1))
            .map(|id| self.name(*id))
            .collect();
        names.join(" / ")
    }

    /// How far `way` leads from `id`: names with "/" between them, whatever
    /// their capitals, that may begin with that of home. Returns the space it
    /// gets to, and the rest of it, for which there is none.
    pub fn reach<'a>(&self, id: u16, way: &'a str) -> (u16, &'a str) {
        let way = way.trim();
        let (name, rest) = way
            .split_once('/')
            .unwrap_or((way, ""));
        let named = |name: &str| {
            self.within(id)
                .iter()
                .find(|space| alike(&space.name, name.trim()))
                .map(|space| space.id)
        };
        let home = id == HOME && alike(name.trim(), self.name(HOME));
        match (named(way), named(name)) {
            (Some(id), _) => (id, ""),
            (None, Some(id)) => self.reach(id, rest),
            (None, None) if home => self.reach(HOME, rest),
            (None, None) => (id, way),
        }
    }

    /// The highest id a space ever had that there is a trace of.
    pub fn highest(&self) -> u16 {
        self.all
            .last()
            .map_or(HOME, |space| space.id)
    }

    /// What a space `id` within `within` can be called, if it is to be called
    /// `name`: a number after it, which it is cut short for if need be, tells
    /// it from others there called the same, and nothing in it reads as the
    /// way between two.
    pub fn called(&self, id: u16, name: &str, within: u16) -> String {
        let words: Vec<&str> = name
            .split_whitespace()
            .filter(|word| *word != "/")
            .collect();
        let name = words.join(" ");
        let cut = |most| {
            let name: String = name.chars().take(most).collect();
            name.trim_end().to_owned()
        };
        let taken = |name: &str| {
            self.all.iter().any(|space| {
                let there = !space.gone && space.id != id;
                there && space.within == within && alike(&space.name, name)
            })
        };
        let numbered = |n: usize| match n {
            1 => cut(LONG),
            n => format!("{} {n}", cut(LONG - 4)),
        };
        (1..=self.all.len())
            .map(numbered)
            .find(|name| !taken(name))
            .unwrap_or_else(|| numbered(self.all.len() + 1))
    }

    /// Has there be a space `id`, called `name`, within `within`, or, of
    /// home, has it be called that.
    pub fn seat(&mut self, id: u16, name: &str, within: u16) {
        let name = name.trim();
        let name: String = name.chars().take(LONG).collect();
        if id == HOME {
            self.home = name;
            self.home
                .truncate(if self.home == NAME { 0 } else { usize::MAX });
            return;
        }
        let space = self.made(id);
        space.gone = false;
        space.within = within;
        space.name = name;
    }

    /// Takes the space `id` away: what is in it is in the one around it.
    pub fn remove(&mut self, id: u16) {
        if let Some(space) = self
            .all
            .iter_mut()
            .find(|space| space.id == id)
        {
            space.gone = true;
        }
        *self = self.tidy();
    }

    /// Divides the space `id` into `pages`: one, undivided, is none.
    pub fn divide(&mut self, id: u16, mut pages: Vec<Page>) {
        if pages == [Page::default()] {
            pages.clear();
        }
        self.made(id).pages = pages;
    }

    /// Files `doc` in the space `id`.
    pub fn file(&mut self, doc: DocID, id: u16) {
        match id {
            HOME => self.filed.remove(&doc),
            id => self.filed.insert(doc, id),
        };
    }

    /// The same, without what says nothing: traces of spaces that nothing is
    /// in, and what is filed in spaces that there is no trace of.
    pub fn tidy(&self) -> Self {
        let mut tidy = self.clone();
        tidy.all
            .sort_by_key(|space| space.id);
        tidy.all
            .dedup_by_key(|space| space.id);
        tidy.all
            .retain(|space| space.id != HOME);
        let there: BTreeSet<u16> = tidy
            .all
            .iter()
            .map(|space| space.id)
            .collect();
        tidy.filed
            .retain(|_, id| there.contains(id));
        tidy.all
            .iter_mut()
            .filter(|space| !there.contains(&space.within))
            .for_each(|space| space.within = HOME);
        loop {
            let held: BTreeSet<u16> = tidy
                .all
                .iter()
                .map(|space| space.within)
                .chain(tidy.filed.values().copied())
                .collect();
            let before = tidy.all.len();
            tidy.all.retain(|space| {
                let says = !space.gone || !space.pages.is_empty();
                says || held.contains(&space.id)
            });
            if tidy.all.len() == before {
                return tidy;
            }
        }
    }

    /// Whether `now` is as each of `ways`, in all that these do not say alike.
    pub fn stands(ways: &[&Spaces], now: &Spaces) -> Vec<bool> {
        let keys = Spaces::told(ways);
        ways.iter()
            .map(|way| {
                keys.iter()
                    .all(|key| way.says(*key, now))
            })
            .collect()
    }

    /// `ways`, if `now` has another space for one that not all of them have,
    /// called the same and in the same one, with that in its place, which all
    /// of them have then: whatever makes a space means one made meanwhile.
    pub fn met(ways: &[&Spaces], now: &Spaces) -> Option<Vec<Spaces>> {
        let twins: BTreeMap<u16, u16> = ways
            .iter()
            .flat_map(|way| way.twins(ways, now))
            .collect();
        let met = |way: &&Spaces| way.joined(&twins, now);
        (!twins.is_empty()).then(|| ways.iter().map(met).collect())
    }

    /// Whether `now` can be had as each of `ways`: every space that these say
    /// otherwise what is in is there, or they make it.
    pub fn open(ways: &[&Spaces], now: &Spaces) -> bool {
        let made = Spaces::seated(ways);
        let there =
            |id: u16| id == HOME || made.contains(&id) || now.get(id).is_some();
        let has = |way: &Spaces, key: &Key| match key {
            Key::Seat(id) => way.get(*id).is_none() || there(way.around(*id)),
            Key::Filed(doc) => there(way.at(doc)),
            Key::Pages(id) => there(*id),
            Key::Home => true,
        };
        let told = Spaces::told(ways);
        ways.iter().all(|way| {
            told.iter()
                .all(|key| has(way, key))
        })
    }

    /// `now` as way `to` of `ways` is, in all that these do not say alike, and
    /// as it is in the rest: a space they only have other traces of stays, if
    /// it is there again.
    pub fn moved(ways: &[&Spaces], to: usize, now: &Spaces) -> Spaces {
        let told = Spaces::told(ways);
        let back = |key: &Key| match key {
            Key::Seat(id) => now.get(*id).is_some(),
            _ => false,
        };
        let mut moved = now.clone();
        Spaces::apart(ways)
            .into_iter()
            .filter(|key| told.contains(key) || !back(key))
            .for_each(|key| moved.take(key, ways[to]));
        moved.tidy()
    }

    /// What there is to do for this to say what `then` does, a space at a
    /// time: all of them as they are before that, and after. A space goes with
    /// its pages and with what is filed in it, or no longer is.
    pub fn parts(&self, then: &Spaces) -> Vec<(Spaces, Spaces)> {
        let ways = [self, then];
        let mut spaces: BTreeMap<u16, Vec<Key>> = BTreeMap::new();
        Spaces::told(&ways)
            .into_iter()
            .for_each(|key| {
                let of = spaces.entry(key.of(&ways));
                of.or_default().push(key);
            });
        spaces
            .into_values()
            .scan(self.clone(), |was, keys| {
                let mut is = was.clone();
                keys.into_iter()
                    .for_each(|key| is.take(key, then));
                let is = is.tidy();
                Some((mem::replace(was, is.clone()), is))
            })
            .collect()
    }

    /// The space that is all `ways` say otherwise than one another, if it is
    /// one.
    pub fn lone(ways: &[&Spaces]) -> Option<u16> {
        let told = Spaces::told(ways);
        let id = told.first()?.of(ways);
        told.iter()
            .all(|key| key.of(ways) == id)
            .then_some(id)
    }

    /// The documents that are not seen in the same space in all of `ways`.
    pub fn moving(ways: &[&Spaces]) -> Vec<DocID> {
        let docs: BTreeSet<DocID> = ways
            .iter()
            .flat_map(|way| way.filed.keys().copied())
            .collect();
        docs.into_iter()
            .filter(|doc| {
                ways.windows(2)
                    .any(|two| two[0].at(doc) != two[1].at(doc))
            })
            .collect()
    }

    /// The spaces that `ways` do not all divide into the same pages.
    pub fn divided(ways: &[&Spaces]) -> BTreeSet<u16> {
        Spaces::told(ways)
            .into_iter()
            .filter_map(|key| match key {
                Key::Pages(id) => Some(id),
                _ => None,
            })
            .collect()
    }

    /// The spaces that `ways` do not all have, call the same, and have in the
    /// same one.
    pub fn seated(ways: &[&Spaces]) -> BTreeSet<u16> {
        let seat = |way: &Spaces, id| {
            let there = id == HOME || way.get(id).is_some();
            there.then(|| (way.name(id).to_owned(), way.around(id)))
        };
        let ids: BTreeSet<u16> = ways
            .iter()
            .flat_map(|way| way.below(HOME))
            .collect();
        ids.into_iter()
            .filter(|id| {
                ways.windows(2)
                    .any(|two| seat(two[0], *id) != seat(two[1], *id))
            })
            .collect()
    }

    /// Whether `then` has all of these as they are, and what it says otherwise
    /// is only what else there is, and where documents are.
    pub fn grows(&self, then: &Spaces) -> bool {
        let ways = [self, then];
        Spaces::seated(&ways)
            .into_iter()
            .chain(Spaces::divided(&ways))
            .all(|id| id != HOME && self.get(id).is_none())
    }

    /// Whether all that `then` says otherwise is of one of these, and that
    /// only what it is called, or in, or that it is gone.
    pub fn slight(&self, then: &Spaces) -> bool {
        let ways = [self, then];
        let there = |id| id == HOME || self.get(id).is_some();
        let still = Spaces::moving(&ways).is_empty()
            && Spaces::divided(&ways).is_empty();
        still && Spaces::lone(&ways).is_some_and(there)
    }

    /// All of what `ways` say that they do not say alike, but for traces of
    /// what is gone.
    fn told(ways: &[&Spaces]) -> Vec<Key> {
        let differs = |key: &Key| {
            ways.windows(2)
                .any(|two| !two[0].says(*key, two[1]))
        };
        let mut keys = Spaces::apart(ways);
        keys.retain(differs);
        keys
    }

    /// All of what `ways` say that they do not say alike.
    fn apart(ways: &[&Spaces]) -> Vec<Key> {
        let keys: BTreeSet<Key> = ways
            .iter()
            .flat_map(|way| way.keys())
            .collect();
        let differs = |key: &Key| {
            ways.windows(2)
                .any(|two| !two[0].same(*key, two[1]))
        };
        keys.into_iter()
            .filter(differs)
            .collect()
    }

    /// All it says something of.
    fn keys(&self) -> Vec<Key> {
        let filed = self
            .filed
            .keys()
            .map(|doc| Key::Filed(*doc));
        self.all
            .iter()
            .flat_map(|space| [Key::Seat(space.id), Key::Pages(space.id)])
            .chain(filed)
            .chain([Key::Home])
            .collect()
    }

    /// Whether `other` says the same of `key`, to the letter: traces of what
    /// is gone are.
    fn same(&self, key: Key, other: &Spaces) -> bool {
        let trace = |spaces: &Spaces, id| {
            spaces
                .row(id)
                .filter(|space| space.gone)
                .map(|space| (space.name.clone(), space.within))
        };
        let traced = match key {
            Key::Filed(doc) => self.filed.get(&doc) == other.filed.get(&doc),
            Key::Seat(id) => trace(self, id) == trace(other, id),
            _ => true,
        };
        traced && self.says(key, other)
    }

    /// Whether `other` says the same of `key`, a space gone being as one that
    /// never was, and what is in it where it is seen.
    fn says(&self, key: Key, other: &Spaces) -> bool {
        let seat = |spaces: &Spaces, id| {
            spaces
                .get(id)
                .map(|space| (space.name.clone(), space.within))
        };
        match key {
            Key::Pages(id) => self.pages(id) == other.pages(id),
            Key::Filed(doc) => self.at(&doc) == other.at(&doc),
            Key::Seat(id) => seat(self, id) == seat(other, id),
            Key::Home => self.home == other.home,
        }
    }

    /// The pages of the space `id`, there or gone.
    pub fn pages(&self, id: u16) -> &[Page] {
        self.row(id)
            .map_or(&[], |space| &space.pages)
    }

    /// Has it say of `key` what `way` does. A space `way` knows nothing of
    /// leaves a trace, for what is in it.
    fn take(&mut self, key: Key, way: &Spaces) {
        match key {
            Key::Pages(id) => self.divide(id, way.pages(id).to_vec()),
            Key::Home => self.home.clone_from(&way.home),
            Key::Filed(doc) => {
                let id = way.filed.get(&doc).copied();
                self.trace(id.unwrap_or(HOME), way);
                self.file(doc, id.unwrap_or(HOME));
            },
            Key::Seat(id) => {
                let around = way
                    .row(id)
                    .map_or(HOME, |space| space.within);
                self.trace(around, way);
                let pages = self.pages(id).to_vec();
                let space = self.made(id);
                *space = match way.row(id) {
                    Some(way) => way.clone(),
                    None => Space {
                        gone: true,
                        ..space.clone()
                    },
                };
                space.pages = pages;
            },
        }
    }

    /// Has there be a trace of the space `id`, and of those around it, as `way`
    /// has them, for what is in it to be in it again if it comes back.
    fn trace(&mut self, id: u16, way: &Spaces) {
        let known = |id: &u16| *id == HOME || self.row(*id).is_some();
        let around = |id: &u16| Some(way.row(*id)?.within);
        let gone: Vec<Space> = successors(Some(id), around)
            .take(way.all.len() + 1)
            .take_while(|id| !known(id))
            .filter_map(|id| way.row(id))
            .map(|space| Space {
                pages: Vec::new(),
                gone: true,
                ..space.clone()
            })
            .collect();
        self.all.extend(gone);
        self.all
            .sort_by_key(|space| space.id);
    }

    /// The spaces of this, one of `ways`, that not all of these have, and
    /// what `now` has for each, as [`Spaces::met`] says.
    fn twins(&self, ways: &[&Spaces], now: &Spaces) -> BTreeMap<u16, u16> {
        let mut twins = BTreeMap::new();
        let new = |space: &Space| !space.gone && now.get(space.id).is_none();
        if !self.all.iter().any(new) {
            return twins;
        }
        let lacks = |id| move |way: &&Spaces| way.get(id).is_none();
        self.below(HOME)
            .into_iter()
            .skip(1)
            .filter(|id| now.get(*id).is_none())
            .filter(|id| ways.iter().any(lacks(*id)))
            .for_each(|id| {
                let around = self.around(id);
                let around = twins
                    .get(&around)
                    .unwrap_or(&around);
                let twin = now
                    .within(*around)
                    .into_iter()
                    .filter(|space| ways.iter().all(lacks(space.id)))
                    .find(|space| alike(&space.name, self.name(id)));
                twins.extend(twin.map(|space| (id, space.id)));
            });
        twins
    }

    /// The same, with what `now` has for each of `twins` in its place.
    fn joined(&self, twins: &BTreeMap<u16, u16>, now: &Spaces) -> Spaces {
        let of = |id: u16| {
            let twin = twins
                .get(&id)
                .filter(|_| self.get(id).is_some());
            *twin.unwrap_or(&id)
        };
        let mut joined = self.clone();
        joined
            .filed
            .values_mut()
            .for_each(|id| *id = of(*id));
        joined
            .all
            .retain(|space| of(space.id) == space.id);
        joined
            .all
            .iter_mut()
            .for_each(|space| space.within = of(space.within));
        twins
            .iter()
            .for_each(|(id, twin)| {
                let pages = match self.pages(*id) {
                    [] => now.pages(*twin),
                    pages => pages,
                };
                joined.seat(*twin, now.name(*twin), now.around(*twin));
                joined.divide(*twin, pages.to_vec());
            });
        joined
    }

    /// What each of `ways` calls the spaces that not all of them have, where
    /// they do, and by that name: by the way to them, if all call them the
    /// same.
    pub fn own(ways: &[&Spaces]) -> Vec<Vec<String>> {
        let seats: Vec<u16> = Spaces::apart(ways)
            .into_iter()
            .filter_map(|key| match key {
                Key::Seat(id) => Some(id),
                Key::Home => Some(HOME),
                _ => None,
            })
            .collect();
        let there = |way: &&&Spaces, id| id == HOME || way.get(id).is_some();
        let alike = |id| {
            let mut names = ways
                .iter()
                .filter(|way| there(way, id))
                .map(|way| way.name(id));
            let first = names.next();
            names.all(|name| Some(name) == first)
                && ways
                    .iter()
                    .all(|way| there(&way, id))
        };
        ways.iter()
            .map(|way| {
                seats
                    .iter()
                    .filter(|id| there(&way, **id))
                    .map(|id| match alike(*id) {
                        false => way.name(*id).to_owned(),
                        true => way.trail(*id),
                    })
                    .collect()
            })
            .collect()
    }

    /// How many documents are filed otherwise in `other`.
    pub fn refiled(&self, other: &Spaces) -> usize {
        Spaces::apart(&[self, other])
            .iter()
            .filter(|key| matches!(key, Key::Filed(_)))
            .count()
    }
}

record!(Spaces { home, filed, all });

record!(Space {
    id,
    within,
    gone,
    name,
    pages
});

#[cfg(test)]
mod test {
    use super::*;

    fn doc(n: u8) -> DocID {
        DocID::new([n; 16])
    }

    /// Science, with Physics and, in that, Papers; and Cooking.
    fn some() -> Spaces {
        let mut spaces = Spaces::default();
        spaces.seat(1, "Science", HOME);
        spaces.seat(2, "Physics", 1);
        spaces.seat(3, "Papers", 2);
        spaces.seat(4, "Cooking", HOME);
        spaces.file(doc(1), 1);
        spaces.file(doc(3), 3);
        spaces
    }

    #[test]
    fn a_space_holds_what_is_in_it_to_any_depth() {
        let spaces = some();
        assert_eq!(spaces.path(3), [HOME, 1, 2, 3]);
        assert_eq!(spaces.trail(3), "Science / Physics / Papers");
        assert_eq!(spaces.trail(HOME), "Home");
        assert_eq!(spaces.below(1), [1, 2, 3]);
        assert_eq!(spaces.below(HOME), [HOME, 4, 1, 2, 3], "by name");
        assert_eq!(
            (spaces.at(&doc(3)), spaces.at(&doc(9))),
            (3, HOME)
        );
        assert_eq!((spaces.around(2), spaces.around(HOME)), (1, HOME));
        assert_eq!(spaces.path(77), [HOME], "unheard of");
    }

    #[test]
    fn a_name_is_cut_short_only_for_the_number_it_needs() {
        let mut spaces = some();
        let long = "a".repeat(LONG);
        assert_eq!(spaces.called(7, &long, HOME), long);
        spaces.seat(7, &long, HOME);
        let next = spaces.called(8, &long, HOME);
        assert_eq!(next, format!("{} 2", &long[4..]));
        assert_eq!(
            spaces.called(8, " Lab /  notes ", HOME),
            "Lab notes"
        );
    }

    #[test]
    fn what_was_in_a_space_removed_is_around_it_and_back_with_it() {
        let before = some();
        let mut spaces = before.clone();
        spaces.remove(3);
        spaces.remove(2);
        assert_eq!(spaces.at(&doc(3)), 1, "past both");
        spaces.remove(4);
        assert!(spaces.row(4).is_none(), "nothing was in it");
        spaces.seat(3, "Papers", 2);
        assert_eq!(spaces.path(3), [HOME, 1, 3]);
        spaces.seat(2, "Physics", 1);
        spaces.seat(4, "Cooking", HOME);
        assert_eq!(spaces, before);
    }

    #[test]
    fn spaces_each_in_the_other_are_still_reached() {
        let mut spaces = some();
        spaces.seat(1, "Science", 3);
        assert_eq!(spaces.path(3), [HOME, 1, 2, 3], "as if at home");
        assert_eq!(spaces.below(HOME), [HOME, 4, 1, 2, 3]);
        spaces.seat(4, "Cooking", 2);
        assert_eq!(spaces.path(4), [HOME, 1, 2, 4]);
        [1, 2, 3]
            .into_iter()
            .for_each(|id| spaces.remove(id));
        assert_eq!((spaces.near(3), spaces.around(4)), (HOME, HOME));
    }

    #[test]
    fn one_way_of_several_is_had_and_left_and_the_rest_let_be() {
        let was = some();
        let mut by_year = was.clone();
        by_year.remove(2);
        by_year.seat(5, "2026", 1);
        by_year.file(doc(3), 5);
        by_year.file(doc(7), 5);
        by_year.divide(5, vec![Page::default(); 2]);
        let ways = [&was, &by_year.tidy()];
        assert_eq!(Spaces::stands(&ways, &was), [true, false]);
        let mut now = Spaces::moved(&ways, 1, &was);
        assert_eq!(now, by_year.tidy());
        now.seat(4, "Baking", HOME);
        now.file(doc(8), 4);
        now.file(doc(9), 5);
        assert_eq!(
            Spaces::stands(&ways, &now),
            [false, true],
            "still"
        );
        let back = Spaces::moved(&ways, 0, &now);
        assert_eq!(Spaces::stands(&ways, &back), [true, false]);
        assert_eq!((back.name(4), back.at(&doc(8))), ("Baking", 4));
        assert_eq!(back.at(&doc(9)), 1, "filed since: around it");
        now.file(doc(3), 4);
        assert_eq!(Spaces::stands(&ways, &now), [false, false]);
        let own = Spaces::own(&ways);
        assert_eq!(own, [vec!["Physics"], vec!["2026"]]);
    }

    #[test]
    fn a_document_is_where_it_is_seen_whatever_it_was_in_before() {
        let was = some();
        let mut is = was.clone();
        is.file(doc(8), 1);
        let ways = [&was, &is];
        let mut now = is.clone();
        now.seat(5, "Passing", 1);
        now.file(doc(8), 5);
        assert_eq!(Spaces::stands(&ways, &now), [false, false]);
        now.remove(5);
        assert_eq!(now.at(&doc(8)), 1);
        assert_eq!(Spaces::stands(&ways, &now), [false, true]);
        let back = Spaces::moved(&ways, 0, &now);
        assert_eq!(Spaces::stands(&ways, &back), [true, false]);
        now.remove(1);
        let without = Spaces::stands(&ways, &now);
        assert_eq!(without, [true, false], "at home again");
    }

    #[test]
    fn two_offers_of_the_same_new_space_make_one() {
        let was = some();
        let offer = |[unit, course]: [u16; 2], name: &str, n: u8| {
            let mut is = was.clone();
            is.seat(unit, "University", HOME);
            is.seat(course, name, unit);
            is.file(doc(n), course);
            [was.clone(), is]
        };
        let maths = offer([6, 8], "Maths", 1);
        let physics = offer([10, 12], "Physics", 3);
        let had = |ways: &[Spaces; 2], now: &Spaces| {
            let ways = ways.each_ref();
            let met = Spaces::met(&ways, now);
            met.unwrap_or(ways.map(Spaces::clone).into())
        };
        let to = |ways: &[Spaces; 2], to: usize, now: &Spaces| {
            let ways = had(ways, now);
            let ways: Vec<&Spaces> = ways.iter().collect();
            assert!(Spaces::open(&ways, now));
            assert!(Spaces::stands(&ways, now)[1 - to], "it can");
            Spaces::moved(&ways, to, now)
        };
        let one = to(&maths, 1, &was);
        assert_eq!(one, maths[1], "the first makes both");
        let both = to(&physics, 1, &one);
        let names = |now: &Spaces| -> Vec<String> {
            now.below(HOME)
                .into_iter()
                .map(|id| now.trail(id))
                .filter(|way| way.starts_with("University"))
                .collect()
        };
        assert_eq!(
            names(&both),
            [
                "University",
                "University / Maths",
                "University / Physics"
            ]
        );
        assert_eq!(
            both.trail(both.at(&doc(3))),
            "University / Physics"
        );
        assert_eq!(to(&physics, 0, &both), one, "and back");
    }

    #[test]
    fn a_way_into_a_space_removed_since_cannot_be_had() {
        let was = some();
        let mut is = was.clone();
        is.file(doc(1), 4);
        is.seat(5, "Tides", 2);
        is.file(doc(3), 5);
        let ways = [&was, &is];
        assert!(Spaces::open(&ways, &was) && Spaces::open(&ways, &is));
        [
            (4, "it went to"),
            (3, "it was in"),
            (2, "one is made in"),
        ]
        .into_iter()
        .for_each(|(id, why)| {
            let mut now = was.clone();
            now.remove(id);
            assert!(!Spaces::open(&ways, &now), "{why}");
        });
        let mut now = was.clone();
        now.seat(7, "Letters", HOME);
        now.remove(7);
        assert!(Spaces::open(&ways, &now), "it has none of that");
    }

    #[test]
    fn a_space_comes_back_alone_with_what_was_in_it() {
        let before = some();
        let mut after = before.clone();
        after.remove(3);
        after.remove(2);
        after.file(doc(3), 4);
        after.seat(4, "Baking", HOME);
        after.seat(6, "Travel", HOME);
        let parts = after.parts(&before);
        let of = |(was, is): &(Spaces, Spaces)| Spaces::lone(&[was, is]);
        let ids: Vec<Option<u16>> = parts.iter().map(of).collect();
        assert_eq!(ids, [Some(2), Some(3), Some(4), Some(6)]);
        let made = |now: Spaces, part: usize, to: usize| {
            let (was, is) = &parts[part];
            let now = Spaces::moved(&[was, is], to, &now);
            assert!(Spaces::stands(&[was, is], &now)[to]);
            now
        };
        let papers = made(after.clone(), 1, 1);
        assert_eq!(
            papers.path(3),
            [HOME, 1, 3],
            "Physics is still gone"
        );
        assert_eq!(papers.at(&doc(3)), 3);
        assert_eq!(papers.name(4), "Baking");
        let both = made(papers.clone(), 0, 1);
        assert_eq!(both.path(3), [HOME, 1, 2, 3]);
        let back = made(both, 1, 0);
        assert_eq!((back.at(&doc(3)), back.get(3)), (4, None));
        let all = (0..4).fold(after, |now, part| made(now, part, 1));
        assert_eq!(all.parts(&before), []);
    }
}
