//! # Graft Module
//!
//! Lists that say in several ways what one thing is to be, as the states of
//! a control do of the library's pages. Each has things of its own, that not
//! all of the lists have, among those they all share. What the thing is now
//! may have changed since they were written: it is still as one of them if
//! it has all that is that one's own and nothing that is only the others'.
//! To make it as another is to put that one's own in the place of those, and
//! to leave alone all that none of them brought. A thing of theirs that was
//! itself changed since is known by what makes it `kin` to what it was: if
//! it is one they do not share, what the thing is now is as none of them.

/* TYPE ALIASES */

/// Whether one thing is another, changed.
type Kin<T> = fn(&T, &T) -> bool;

/* API STRUCTURES */

/// Lists that share all they do not have of their own, in the same order.
#[derive(Debug)]
pub struct Graft<'a, T> {
    /// The things of each that not all have, each with how many of those
    /// they share come before it.
    own: Vec<Vec<(usize, &'a T)>>,
    lists: Vec<&'a [T]>,
    kin: Kin<T>,
}

/* IMPLEMENTATIONS */

impl<'a, T: Clone + PartialEq> Graft<'a, T> {
    /// That of `lists`, of things that are the same one, changed, if they
    /// are `kin`; nothing if they differ only as wholes: where one has
    /// a thing twice, or what they share stands in another order, or they
    /// have nothing of their own.
    pub fn new(lists: Vec<&'a [T]>, kin: Kin<T>) -> Option<Self> {
        let shares = |thing: &T| {
            lists
                .iter()
                .all(|list| list.contains(thing))
        };
        let shared = |list: &'a [T]| -> Vec<&'a T> {
            list.iter()
                .filter(|thing| shares(thing))
                .collect()
        };
        let twice = lists.iter().any(|list| {
            list.iter()
                .enumerate()
                .any(|(n, thing)| list[..n].contains(thing))
        });
        let first = shared(lists.first()?);
        let alike = lists
            .iter()
            .all(|list| shared(list) == first);
        let own: Vec<Vec<(usize, &T)>> = lists
            .iter()
            .map(|list| {
                list.iter()
                    .scan(0, |before, thing| {
                        let shared = shares(thing);
                        *before += usize::from(shared);
                        Some((!shared).then_some((*before, thing)))
                    })
                    .flatten()
                    .collect()
            })
            .collect();
        let differ = own
            .iter()
            .any(|own| !own.is_empty());
        (alike && differ && !twice).then_some(Graft { own, lists, kin })
    }

    /// What list `n` has of its own.
    pub fn own(&self, n: usize) -> Vec<&'a T> {
        self.own[n]
            .iter()
            .map(|(_, thing)| *thing)
            .collect()
    }

    /// Whether `now` is as each of the lists: it has all that is that one's
    /// own, nothing that is only the others', and none of these changed.
    pub fn stands(&self, now: &[T]) -> Vec<bool> {
        let changed = self.changed(now);
        (0..self.lists.len())
            .map(|n| {
                let mut own = self.own(n).into_iter();
                let others = |thing: &T| self.only_others(n, thing);
                !changed
                    && own.all(|thing| now.contains(thing))
                    && !now.iter().any(others)
            })
            .collect()
    }

    /// Whether `now` has a thing that not all of the lists have, changed: one
    /// that none of them has, kin to some of those, of which it has none.
    fn changed(&self, now: &[T]) -> bool {
        let own = || {
            self.own
                .iter()
                .flatten()
                .map(|(_, one)| *one)
        };
        now.iter()
            .filter(|thing| {
                !self
                    .lists
                    .iter()
                    .any(|list| list.contains(thing))
            })
            .any(|thing| {
                let kin = || own().filter(|one| (self.kin)(one, thing));
                kin().next().is_some() && !kin().any(|one| now.contains(one))
            })
    }

    /// `now` made as list `to` is: its own things put where those of the
    /// others stood, or else where they stand in it. Never empty, if the
    /// list is not.
    pub fn moved(&self, to: usize, now: &[T]) -> Vec<T> {
        let known = self.known(now);
        let changed = |thing: T| {
            let at = known
                .iter()
                .position(|one| *one == thing);
            at.map_or(thing, |at| now[at].clone())
        };
        let made: Vec<T> = self.own[to]
            .iter()
            .fold(known.clone(), |mut all, (gap, thing)| {
                if !all.contains(thing) {
                    let at = self.place(to, (*gap, thing), &all);
                    all.insert(at, (*thing).clone());
                }
                all
            })
            .into_iter()
            .filter(|thing| !self.only_others(to, thing))
            .map(changed)
            .collect();
        match made.is_empty() {
            true => self.lists[to].to_vec(),
            false => made,
        }
    }

    /// The things of `now` as the lists have them: each that none of them
    /// has, as the only one it is kin to, if `now` lacks that.
    fn known(&self, now: &[T]) -> Vec<T> {
        let theirs = self
            .lists
            .iter()
            .copied()
            .flatten()
            .fold(Vec::new(), |mut all: Vec<&T>, thing| {
                if !all.contains(&thing) {
                    all.push(thing);
                }
                all
            });
        now.iter()
            .enumerate()
            .map(|(n, thing)| {
                let mut kin = theirs
                    .iter()
                    .filter(|one| (self.kin)(one, thing));
                let only = kin
                    .next()
                    .filter(|_| kin.next().is_none());
                let taken = |one: &T| {
                    now.contains(one)
                        || now[..n]
                            .iter()
                            .any(|other| (self.kin)(one, other))
                };
                match only {
                    Some(one) if !taken(one) => (*one).clone(),
                    _ => thing.clone(),
                }
            })
            .collect()
    }

    /// Whether some of the lists have `thing`, but not list `n`.
    fn only_others(&self, n: usize, thing: &T) -> bool {
        !self.lists[n].contains(thing)
            && self
                .lists
                .iter()
                .any(|list| list.contains(thing))
    }

    /// Where in `all` the `thing` of list `to`'s own goes, `gap` of what the
    /// lists share being before it: after the one of its own before it;
    /// where what it takes the place of stands; after the nearest before it
    /// that is there, or before the nearest after it; or last.
    fn place(&self, to: usize, (gap, thing): (usize, &T), all: &[T]) -> usize {
        let find = |thing: &T| {
            all.iter()
                .position(|one| one == thing)
        };
        let list = self.lists[to];
        let at = list
            .iter()
            .position(|one| one == thing)
            .unwrap_or(0);
        let mine = |one: &&T| {
            self.own[to]
                .iter()
                .any(|(_, own)| own == one)
        };
        let after = list[..at]
            .last()
            .filter(mine)
            .and_then(find)
            .map(|at| at + 1);
        let instead = || {
            self.own
                .iter()
                .flatten()
                .filter(|(other, one)| {
                    *other == gap && self.only_others(to, one)
                })
                .filter_map(|(_, one)| find(one))
                .min()
        };
        let before = || {
            list[..at]
                .iter()
                .rev()
                .find_map(find)
                .map(|at| at + 1)
        };
        let next = || {
            list[at + 1..]
                .iter()
                .find_map(find)
        };
        after
            .or_else(instead)
            .or_else(before)
            .or_else(next)
            .unwrap_or(all.len())
    }
}

#[cfg(test)]
mod test {
    use super::*;

    use proptest::collection::vec;
    use proptest::prelude::any;
    use proptest::proptest;
    use proptest::sample::subsequence;
    use proptest::strategy::Strategy;

    /// Whether two things are one, changed: a digit is any other.
    fn kin(one: &char, two: &char) -> bool {
        one == two || (one.is_ascii_digit() && two.is_ascii_digit())
    }

    /// What the lists `lists`, a letter for each thing, make of `now`: which
    /// it is as, and what it is made as each.
    fn made(lists: &[&str], now: &str) -> (Vec<bool>, Vec<String>) {
        let lists: Vec<Vec<char>> = lists
            .iter()
            .map(|list| list.chars().collect())
            .collect();
        let lists: Vec<&[char]> = lists
            .iter()
            .map(|list| &list[..])
            .collect();
        let now: Vec<char> = now.chars().collect();
        let count = lists.len();
        let graft = Graft::new(lists, kin).unwrap();
        let moved = (0..count)
            .map(|to| {
                graft
                    .moved(to, &now)
                    .iter()
                    .collect()
            })
            .collect();
        (graft.stands(&now), moved)
    }

    #[test]
    fn what_came_since_is_let_be_and_the_rest_is_as_a_list_has_it() {
        let cases = [
            (
                &["abc", "abcN"][..],
                "abcN",
                [false, true],
                ["abc", "abcN"],
            ),
            (
                &["abc", "abcN"],
                "abcNx",
                [false, true],
                ["abcx", "abcNx"],
            ),
            (
                &["abc", "abcN"],
                "xacb",
                [true, false],
                ["xacb", "xacNb"],
            ),
            (
                &["abc", "aNbc"],
                "axbc",
                [true, false],
                ["axbc", "aNxbc"],
            ),
            (
                &["abc", "aBc"],
                "axbc",
                [true, false],
                ["axbc", "axBc"],
            ),
            (
                &["abc", "aBc"],
                "aQc",
                [false, false],
                ["abQc", "aBQc"],
            ),
            (
                &["abc", "XY"],
                "abxc",
                [true, false],
                ["abxc", "XYx"],
            ),
            (
                &["abc", "XY"],
                "Xx",
                [false, false],
                ["abcx", "XYx"],
            ),
            (&["a", "aN"], "N", [false, true], ["a", "N"]),
            (&["abc", "c"], "c", [false, true], ["abc", "c"]),
            (&["a", "a1"], "a2", [false, false], ["a", "a2"]),
            (&["a1", "a"], "a2", [false, false], ["a2", "a"]),
            (
                &["a1", "a2"],
                "a13",
                [true, false],
                ["a13", "a23"],
            ),
            (&["1b", "1"], "2x", [false, true], ["2bx", "2x"]),
            (
                &["a1", "a2"],
                "a3",
                [false, false],
                ["a13", "a23"],
            ),
            (&["a", "a1"], "a12", [false, true], ["a2", "a12"]),
        ];
        cases
            .into_iter()
            .for_each(|(lists, now, stands, moved)| {
                assert_eq!(made(lists, now).0, stands, "{lists:?} {now}");
                assert_eq!(made(lists, now).1, moved, "{lists:?} {now}");
            });
    }

    #[test]
    fn lists_that_differ_only_as_wholes_have_nothing_of_their_own() {
        let of = |one: &str, two: &str| {
            let [one, two] = [one, two].map(|list| list.chars().collect());
            let (one, two): (Vec<char>, Vec<char>) = (one, two);
            Graft::new(vec![&one[..], &two[..]], char::eq).is_some()
        };
        assert!(of("ab", "abc"));
        assert!(!of("ab", "ba"), "in another order");
        assert!(!of("ab", "bac"), "that and one more");
        assert!(!of("aa", "ab"), "one twice");
        assert!(!of("ab", "ab"));
    }

    /// Two lists, and what became of the first or the second since.
    fn changed() -> impl Strategy<Value = (Vec<u8>, Vec<u8>, Vec<u8>)> {
        let things: Vec<u8> = (0..8).collect();
        let list = subsequence(things, 1..8);
        let since = (vec(any::<u8>(), 0..4), any::<bool>());
        (list.clone(), list, since).prop_map(|(one, two, (at, second))| {
            let from = if second { &two } else { &one };
            let now =
                (100..)
                    .zip(at)
                    .fold(from.clone(), |mut now, (thing, at)| {
                        now.insert(usize::from(at) % (now.len() + 1), thing);
                        now
                    });
            (one, two, now)
        })
    }

    proptest! {
        /// However many things were put among a list's since, it stands as
        /// that list, and made as the other it stands as that; and made as
        /// the first again it has all that it had.
        #[test]
        fn a_change_is_made_and_taken_back_whatever_was_put_in(
            (one, two, now) in changed(),
        ) {
            let Some(graft) = Graft::new(vec![&one, &two], u8::eq) else {
                return Ok(());
            };
            assert_eq!(graft.moved(1, &one), two, "exactly, if nothing was");
            let sorted = |mut list: Vec<u8>| {
                list.sort_unstable();
                list
            };
            let stands = graft.stands(&now);
            let from = usize::from(!stands[0]);
            assert!(stands[from], "{stands:?}");
            let made = graft.moved(1 - from, &now);
            assert!(graft.stands(&made)[1 - from], "{made:?}");
            assert!((100..104).all(|x| now.contains(&x) == made.contains(&x)));
            let back = graft.moved(from, &made);
            assert_eq!(sorted(back), sorted(now));
        }
    }
}
