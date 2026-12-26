//! # Shown Module
//!
//! Whether an interactive bubble shows all that a tap on it changes, as the
//! person is to see what they agree to: what no part of it is a view of is
//! told under its control in an older one, and has a new one refused. Options
//! that can be drawn as what they make show that themselves, unless a part
//! does.

use stepanova_core::applet::Applet;
use stepanova_core::applet::Control;
use stepanova_core::applet::Facet;
use stepanova_core::applet::Look as Shown;
use stepanova_core::applet::Part;
use stepanova_core::applet::Sight;
use stepanova_core::applet::Told;
use stepanova_core::applet::Value;
use stepanova_core::applet::View;
use stepanova_core::entry::Fact;

use crate::bubble::exhibit::listed;
use crate::bubble::laid::Lit;
use crate::bubble::object::option;
use crate::bubble::things::Things;

/* CONSTANTS */

/// How many options are drawn side by side at most.
pub(super) const TILES: usize = 5;
/// More room than anything needs.
const PLENTY: f32 = 1e6;

/* IMPLEMENTATIONS */

/// What the first control of `applet` changes, things being as `things` say,
/// that no part shows before a tap; or of which none shows what that would
/// bring, neither before it, as what would be, nor after it, as what is; of
/// a job, when it runs and what it asks, in words, each if it changes.
/// Options drawn, or named as what they make, show that; and tags given
/// along with something else are left out, as there may be hundreds.
pub fn unshown(applet: &Applet, things: &Things) -> Vec<(Told, Option<Facet>)> {
    let now = |value: &Value| things.on(applet, value);
    let controls = applet.controls();
    let Some(control) = controls.first() else {
        return Vec::new();
    };
    let told = control.told(&now);
    if tiled(applet, things, control).is_some() {
        return Vec::new();
    }
    let before = control.chosen(&now).unwrap_or(0);
    let all: Vec<Vec<&View>> = (0..control.states.len())
        .map(|state| {
            applet
                .parts
                .iter()
                .flat_map(|part| views(part, Some(state)))
                .collect()
        })
        .collect();
    let shows = |told: &Told, at: u16, facet: Option<Facet>, to: usize| {
        let of = |view: &&&View| {
            view.which.contains(&at)
                && (view.facet.is_none() || view.facet == facet)
                && !(view.words && unsaid(told, to, facet))
        };
        let would = |view: &View| {
            view.sight == Sight::Both || view.sight == Sight::State(to as u16)
        };
        let is = |view: &View| would(view) || view.sight == Sight::Now;
        let first = || all[before].iter().filter(of);
        let then = || all[to].iter().filter(of);
        let brings =
            first().any(|view| would(view)) || then().any(|view| is(view));
        brings && first().next().is_some()
    };
    let shown = |told: &Told, facet: Option<Facet>| {
        let states = 0..told.states.len();
        states
            .filter(|to| *to != before)
            .flat_map(|to| {
                told.at
                    .iter()
                    .map(move |at| (*at, to))
            })
            .all(|(at, to)| shows(told, at, facet, to))
    };
    let alone = told.iter().all(along);
    told.into_iter()
        .filter(|told| alone || !along(told))
        .filter(|told| !echoed(control, told))
        .flat_map(|told| {
            facets(&told)
                .into_iter()
                .filter(|facet| !shown(&told, *facet))
                .map(|facet| (told.clone(), facet))
                .collect::<Vec<(Told, Option<Facet>)>>()
        })
        .collect()
}

/// Whether the options of the first control of `applet` are drawn, each as
/// what it makes, things being as `things` say.
pub fn pictured(applet: &Applet, things: &Things) -> bool {
    applet
        .controls()
        .first()
        .is_some_and(|control| tiled(applet, things, control).is_some())
}

/// What the options of `control` are of, if each can be drawn as what it
/// makes: one thing, or the library's spaces and its pages, or what it says
/// of some documents, whatever tags go along with that, and of which there
/// is no picture beside them.
pub(super) fn tiled(
    applet: &Applet,
    things: &Things,
    control: &Control,
) -> Option<Vec<Told>> {
    let count = control.states.len();
    let few = (2..=TILES).contains(&count);
    if control.look != Shown::Choice || !few {
        return None;
    }
    let told: Vec<Told> = control
        .told(&|value| things.on(applet, value))
        .into_iter()
        .filter(|told| !along(told))
        .collect();
    let shown = |view: &View| {
        let mut at = told
            .iter()
            .flat_map(|told| &told.at);
        !view.words && at.any(|at| view.which.contains(at))
    };
    let rooms = vec![PLENTY; count];
    let room = (Lit::Is, &rooms[..], things.kit(1.0));
    let one = |told: &Told| (0..count).all(|n| option(told, n, room).is_some());
    let beside = applet
        .parts
        .iter()
        .flat_map(|part| views(part, None))
        .any(shown);
    let held = told
        .iter()
        .all(|told| told.now.is_some());
    let drawn = || match &told[..] {
        [] => false,
        [told] if !listed(told) => one(told),
        [told, pages] if told.spaces().is_some() => {
            pages.divided().is_some() && one(told) && one(pages)
        },
        all => all.iter().all(listed),
    };
    (held && !beside && drawn()).then_some(told)
}

/// What `control`, of this number, changes that no part shows, nor it
/// itself.
pub(super) fn untold(
    applet: &Applet,
    things: &Things,
    (number, control): (u16, &Control),
) -> Vec<Told> {
    if number == 0
        && applet
            .parts
            .iter()
            .flat_map(|part| views(part, None))
            .next()
            .is_some()
    {
        return Vec::new();
    }
    let mut told = control.told(&|value| things.on(applet, value));
    if tiled(applet, things, control).is_some() {
        return Vec::new();
    }
    told.retain(|told| !echoed(control, told));
    told
}

/// What says more of the control that `parts` begin with, right under what
/// that is called, how things are as a rule: words, with no space before them.
pub fn subtitle(parts: &[Part]) -> Option<&Part> {
    match parts {
        [Part::Control(control), Part::Space(0), under, ..]
            if !control.label.is_empty()
                && !matches!(control.look, Shown::Switch | Shown::Check)
                && wordy(under) =>
        {
            Some(under)
        },
        _ => None,
    }
}

/// Whether `told` is a tag that a tap gives, which may go along with something
/// else, and to hundreds of documents.
fn along(told: &Told) -> bool {
    matches!(
        told.states.first(),
        Some(Value::Entry(_, Fact::Tag(_, false)))
    )
}

/// Whether `part` is only words of the interface, or a sentence of how things
/// are.
fn wordy(part: &Part) -> bool {
    match part {
        Part::Each(states) => states.iter().flatten().all(wordy),
        Part::Group(group) => !group.across && group.parts.iter().all(wordy),
        Part::Shows(view) => view.words,
        part => matches!(part, Part::Label(_)),
    }
}

/// Whether `control` shows all that `told` says already: its options are
/// called what each makes of it.
fn echoed(control: &Control, told: &Told) -> bool {
    let labels = control
        .states
        .iter()
        .map(|state| Some(&*state.label));
    matches!(control.look, Shown::Choice | Shown::Steps)
        && told.docs.is_empty()
        && told
            .says
            .iter()
            .map(Option::as_deref)
            .eq(labels)
}

/// The views `part` is or holds, in state `state` of the control, or in any.
fn views(part: &Part, state: Option<usize>) -> Vec<&View> {
    match (part, state) {
        (Part::Shows(view), _) => vec![view],
        (Part::Each(states), Some(state)) => states
            .get(state)
            .into_iter()
            .flatten()
            .flat_map(|part| views(part, Some(state)))
            .collect(),
        _ => part
            .parts()
            .into_iter()
            .flat_map(|part| views(part, state))
            .collect(),
    }
}

/// Whether a sentence on `told` in state `to` leaves out what `facet` is: it
/// says when a job runs, or by which model it asks, and not what.
fn unsaid(told: &Told, to: usize, facet: Option<Facet>) -> bool {
    if told.spaces().is_some() {
        return !told.slight();
    }
    let asked: Vec<&str> = told
        .states
        .iter()
        .filter_map(Value::job)
        .map(|job| &*job.words)
        .collect();
    let new = asked.len() < told.states.len() && !asked.is_empty();
    let differ = asked
        .windows(2)
        .any(|pair| pair[0] != pair[1]);
    let job = told.states[to].job().is_some();
    facet == Some(Facet::Words) && job && (new || differ)
}

/// What of `told` a tap changes that a view has to be of: of a job, when it
/// runs, if it does, and what it asks, each if it differs, and all of it if it
/// is called something else; of all else nothing by itself.
fn facets(told: &Told) -> Vec<Option<Facet>> {
    let [was, is] = &told.states[..] else {
        return vec![None];
    };
    let (was, is) = match (was.job(), is.job()) {
        (Some(was), Some(is)) => (was, is),
        (None, None) => return vec![None],
        _ => return vec![Some(Facet::Time), Some(Facet::Words)],
    };
    let asks = was.words != is.words || was.params != is.params;
    let sides = [
        (was.moved(is) != *was, Facet::Time),
        (asks, Facet::Words),
    ];
    let mut changed: Vec<Option<Facet>> = sides
        .into_iter()
        .filter(|(changed, _)| *changed)
        .map(|(_, facet)| Some(facet))
        .collect();
    if changed.is_empty() || was.title != is.title {
        changed.push(None);
    }
    changed
}

#[cfg(test)]
mod test {
    use super::*;

    use std::iter;

    use stepanova_core::config::Piece;
    use stepanova_core::profile::Size;
    use stepanova_core::routine::Days;
    use stepanova_core::routine::Hours;
    use stepanova_core::routine::Routine;
    use stepanova_core::routine::WORK;

    use crate::bubble::applet::test::EM;
    use crate::bubble::applet::test::asks;
    use crate::bubble::applet::test::being;
    use crate::bubble::applet::test::boxes;
    use crate::bubble::applet::test::button;
    use crate::bubble::applet::test::control;
    use crate::bubble::applet::test::holding;
    use crate::bubble::applet::test::job;
    use crate::bubble::applet::test::joined;
    use crate::bubble::applet::test::large;
    use crate::bubble::applet::test::routine;
    use crate::bubble::applet::test::row;
    use crate::bubble::applet::test::sized;
    use crate::bubble::applet::test::tag;
    use crate::bubble::applet::test::view;
    use crate::bubble::applet::test::words;
    use crate::bubble::laid::Frame;
    use crate::bubble::things::tapped;

    #[test]
    fn what_no_part_shows_of_a_change_is_known() {
        let left = |states: &[Vec<Value>; 2], parts: Vec<Part>| {
            let parts = iter::once(button(states.clone()))
                .chain(parts)
                .collect();
            let things = Things {
                values: states[0].clone(),
                ..Things::default()
            };
            unshown(&holding(parts), &things).len()
        };
        let sizes = [Size::Medium, Size::Large].map(|is| vec![sized(is)]);
        let of = |sight: Sight| view(&[0], sight, false);
        let swap = |sight: Sight, state: usize| {
            let mut states = vec![Vec::new(), Vec::new()];
            states[state].push(of(sight));
            Part::Each(states)
        };
        [
            (vec![], 1),
            (vec![words("Larger.")], 1),
            (vec![of(Sight::State(0))], 1),
            (vec![view(&[9], Sight::Now, false)], 1),
            (vec![of(Sight::State(1))], 0),
            (vec![of(Sight::Now)], 0),
            (vec![view(&[0], Sight::Both, true)], 0),
            (vec![Part::Group(row(vec![of(Sight::Both)]))], 0),
            (vec![swap(Sight::State(1), 1)], 1),
            (vec![swap(Sight::Now, 1)], 1),
            (vec![swap(Sight::Now, 0)], 1),
            (vec![swap(Sight::Now, 0), swap(Sight::Now, 1)], 0),
            (
                vec![swap(Sight::State(0), 0), swap(Sight::Now, 1)],
                0,
            ),
        ]
        .into_iter()
        .for_each(|(parts, count)| {
            assert_eq!(left(&sizes, parts.clone()), count, "{parts:?}");
        });
        let later = Routine {
            hours: Hours::At(vec![480]),
            days: Days::Week(WORK),
            ..routine("News?")
        };
        let jobs = [vec![job("News?")], vec![asks(later)]];
        let facet = |facet: Facet| {
            Part::Shows(View {
                facet: Some(facet),
                which: vec![0],
                ..View::default()
            })
        };
        let pictures = vec![facet(Facet::Hours), facet(Facet::Days)];
        assert_eq!(left(&jobs, pictures), 1, "a picture is not exact");
        let time = || vec![facet(Facet::Time)];
        assert_eq!(left(&jobs, time()), 0, "it asks what it did");
        let none = Value::Config(Piece::Routine(1, None));
        let made = [vec![none], vec![job("News?")]];
        assert_eq!(
            left(&made, vec![swap(Sight::Now, 1)]),
            2,
            "too late"
        );
        assert_eq!(left(&made, time()), 1, "what it asks");
        let two = vec![facet(Facet::Time), facet(Facet::Words)];
        assert_eq!(left(&made, two), 0);
        let tags = |has| [tag(2, has), tag(3, has)].to_vec();
        let given = [tags(false), tags(true)];
        assert_eq!(left(&given, vec![]), 1, "all there is to it");
        assert_eq!(
            left(&given, vec![of(Sight::Both)]),
            1,
            "of one only"
        );
        let both = view(&[0, 1], Sight::Both, false);
        assert_eq!(left(&given, vec![both]), 0);
        let with = |tags: Vec<Value>, size: Size| {
            iter::once(sized(size))
                .chain(tags)
                .collect::<Vec<Value>>()
        };
        let along = |was: bool| {
            [
                with(tags(was), Size::Medium),
                with(tags(!was), Size::Large),
            ]
        };
        let larger = || vec![of(Sight::Now)];
        assert_eq!(
            left(&along(false), larger()),
            0,
            "tags in passing"
        );
        assert_eq!(
            left(&along(true), larger()),
            1,
            "but not what goes"
        );
        let things = Things {
            values: sizes[0].clone(),
            ..Things::default()
        };
        let (_, after) = tapped(&holding(vec![large()]), &things, 1);
        assert_eq!(after.values, sizes[1]);
    }

    #[test]
    fn all_a_tap_does_to_a_job_has_to_be_shown() {
        let news = || routine("News?");
        let none = || Value::Config(Piece::Routine(1, None));
        let view = |facet: Option<Facet>, words: bool| {
            Part::Shows(View {
                sight: Sight::Both,
                which: vec![0],
                facet,
                words,
                ..View::default()
            })
        };
        let left = |[was, is]: [Value; 2], parts: &[Part]| {
            let things = Things {
                values: vec![was.clone()],
                ..Things::default()
            };
            let states = [vec![was], vec![is]];
            let parts = iter::once(button(states))
                .chain(parts.iter().cloned())
                .collect();
            unshown(&holding(parts), &things)
                .into_iter()
                .map(|(_, facet)| facet)
                .collect::<Vec<Option<Facet>>>()
        };
        let (time, asked) = (Some(Facet::Time), Some(Facet::Words));
        let whole = [view(None, false)];
        let told = [view(None, true)];
        let made = || [none(), asks(news())];
        assert_eq!(left(made(), &whole), []);
        assert_eq!(left(made(), &told), [asked], "not in a sentence");
        assert_eq!(left(made(), &[view(asked, true)]), [time, asked]);
        assert_eq!(
            left([asks(news()), none()], &told),
            [],
            "that it goes"
        );
        let paused = Routine { on: None, ..news() };
        let again = || [asks(paused.clone()), job("Any news?")];
        let sides = [view(time, false), view(asked, false)];
        assert_eq!(left(again(), &sides[1..]), [time], "that it runs");
        assert_eq!(left(again(), &sides), []);
        let called = Routine {
            title: "Lakes".into(),
            ..routine("Any news?")
        };
        let renamed = || [asks(news()), asks(called.clone())];
        assert_eq!(left(renamed(), &sides), [None], "its new name");
        assert_eq!(left(renamed(), &whole), []);
        let shown = being(
            vec![
                button([vec![asks(news())], vec![asks(paused.clone())]]),
                view(time, false),
            ],
            vec![asks(paused.clone())],
        );
        assert!(joined(&shown).contains("Paused \u{b7} Oslo time"));
    }

    #[test]
    fn every_option_but_the_one_that_is_so_has_to_be_shown() {
        let sizes = [Size::Large, Size::Medium].map(|is| vec![sized(is)]);
        let left = |n: u16| {
            let choice = control(Shown::Steps, sizes.to_vec());
            let of = view(&[0], Sight::State(n), true);
            let things = Things {
                values: sizes[1].clone(),
                ..Things::default()
            };
            let parts = vec![Part::Control(choice), of];
            unshown(&holding(parts), &things).len()
        };
        assert_eq!([left(0), left(1)], [0, 1]);
    }

    #[test]
    fn options_are_drawn_as_what_they_make_unless_a_part_shows_that() {
        let turns = [None, Some(0), Some(1)];
        let states = turns.map(|to| vec![Value::Config(Piece::Locked(to))]);
        let choice = || Part::Control(control(Shown::Choice, states.to_vec()));
        let now = || states[1].clone();
        let tiles = being(vec![choice()], now());
        let is: Vec<bool> = boxes(&tiles, 3.0)
            .iter()
            .map(|(_, is)| *is)
            .collect();
        assert_eq!(
            is,
            [false, false, true, false],
            "as they are listed"
        );
        let spots: Vec<Frame> = tiles
            .spots
            .iter()
            .map(|(frame, _)| *frame)
            .collect();
        assert!(
            spots
                .iter()
                .all(|spot| spot.3 > 7.0 * EM),
            "all of each"
        );
        let chips = being(
            vec![choice(), view(&[0], Sight::Now, false)],
            now(),
        );
        assert_eq!(boxes(&chips, 5.0).len(), 1, "that part");
        assert!(chips.spots[0].0.3 < 3.0 * EM, "a line of options");
    }
}
