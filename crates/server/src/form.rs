//! # Form Module
//!
//! The forms an interactive bubble comes in, where the agent says only what
//! there is to choose. There are two. What can be told by the eye is chosen by
//! it: the ways a thing can be are drawn, and the one that is tapped holds.
//! All else is a line, its name at one end and its control at the other, and
//! under that, past a fine line, what a tap brings, as far as the line does
//! not say it: the thing itself, as large as the bubble has room for, or, if a
//! sentence tells all of it, that, right under the name.
//!
//! How bubbles look is decided here and in what draws each thing, so that all
//! of them share it, and a better way is one change and not one more thing to
//! tell the agent, which can still have other parts of its own instead.

use stepanova_core::applet::Applet;
use stepanova_core::applet::Control;
use stepanova_core::applet::Facet;
use stepanova_core::applet::Group;
use stepanova_core::applet::Label;
use stepanova_core::applet::Look;
use stepanova_core::applet::Part;
use stepanova_core::applet::Place;
use stepanova_core::applet::Sight;
use stepanova_core::applet::State;
use stepanova_core::applet::Told;
use stepanova_core::applet::Value;
use stepanova_core::applet::View;
use stepanova_core::config::Piece;
use stepanova_core::profile::Clock;
use stepanova_core::routine::Routine;
use stepanova_ui::bubble::exhibit::paged;
use stepanova_ui::bubble::shown::pictured;
use stepanova_ui::bubble::shown::unshown;
use stepanova_ui::bubble::things::Things;

/* CONSTANTS */

/// All measures are in hundredths of an em.
///
/// How far the fine line is from the name and the control over it, and from
/// what is under it: as far as that is from the edge of the bubble.
const OVER: u16 = 250;
const UNDER: u16 = 400;
/// The gap between things side by side.
const ASIDE: u16 = 500;
/// The gap from a name to what it is over.
const TIGHT: u16 = 80;
/// The size of words that only say more of what they are with.
pub(crate) const SMALL: u16 = 90;
/// How many lines of what a job asks show of a new one, and of one that is
/// asked otherwise.
const NEW: u16 = 4;
const OTHER: u16 = 8;
/// How long what says when a job runs is at most, in letters, to stand in one
/// line beside that.
const BRIEF: usize = 30;
/// How many things are drawn side by side at most.
const MOST: usize = 4;
/// What the way things are is called where nothing else says it, and the one
/// other there is.
pub(crate) const BEFORE: &str = "Until now";
const AFTER: &str = "From now on";
/// The state of a button in which its change is made.
const MADE: Sight = Sight::State(1);

/* TYPE ALIASES */

/// Something a tap changes that is not shown yet: what, and which sides of it.
type Missing<'a> = (&'a Told, Vec<Option<Facet>>);

/* ENUMERATIONS */

/// How a thing is best shown.
enum Shape {
    /// Set out over the whole width.
    Wide(Part),
    /// Drawn, in the middle or beside others.
    Drawn(Part),
    /// Told in a sentence.
    Told(Part),
}

/* Utilities for Applet */

/// The bubble that `control` alone makes, things being as `things` say, with
/// `under` its name what the agent has there.
pub(crate) fn formed(
    control: Control,
    under: Option<Part>,
    things: &Things,
) -> Vec<Part> {
    if let Some(choice) = seen(&control, things) {
        return vec![Part::Control(choice)];
    }
    let applet = Applet {
        parts: headed(control.clone(), under.clone()),
        ..Applet::default()
    };
    let missing = mapped(unshown(&applet, things));
    let sides = missing.iter().fold(
        Vec::new(),
        |mut all: Vec<Missing>, (told, facet)| {
            match all.last_mut() {
                Some((last, sides)) if last.at == told.at => {
                    sides.push(*facet);
                },
                _ => all.push((told, vec![*facet])),
            }
            all
        },
    );
    let alone = sides.len() == 1;
    let shapes: Vec<Shape> = sides
        .iter()
        .map(|one| shaped(one, alone))
        .collect();
    if let ([Shape::Told(words)], None) = (&shapes[..], &under) {
        return headed(control, Some(small(words.clone())));
    }
    ruled(applet.parts, abreast(shapes, &sides))
}

/// `missing`, the library's own pages with its spaces if both are there to be
/// seen, for one map to have all of it.
fn mapped(missing: Vec<(Told, Option<Facet>)>) -> Vec<(Told, Option<Facet>)> {
    let map = |told: &Told| told.spaces().is_some() && !told.slight();
    let pages: Vec<u16> = missing
        .iter()
        .filter(|(told, _)| paged(told))
        .flat_map(|(told, _)| told.at.clone())
        .collect();
    if pages.is_empty()
        || !missing
            .iter()
            .any(|(told, _)| map(told))
    {
        return missing;
    }
    missing
        .into_iter()
        .filter(|(told, _)| !paged(told))
        .map(|(told, facet)| match map(&told) {
            true => {
                let at = [&told.at[..], &pages].concat();
                (Told { at, ..told }, facet)
            },
            false => (told, facet),
        })
        .collect()
}

/// `control`, and what stands `under` its name.
pub(crate) fn headed(control: Control, under: Option<Part>) -> Vec<Part> {
    [Part::Control(control)]
        .into_iter()
        .chain(
            under
                .into_iter()
                .flat_map(|under| [Part::Space(0), under]),
        )
        .collect()
}

/// `head`, and `more` under it, past a fine line, if there is more. The line is
/// there while something is under it.
pub(crate) fn ruled(head: Vec<Part>, more: Vec<Part>) -> Vec<Part> {
    let blank = |part: &Part| matches!(part, Part::Space(_) | Part::Line);
    let more: Vec<Part> = more
        .into_iter()
        .skip_while(blank)
        .collect();
    let line = |parts: Vec<Part>| -> Vec<Part> {
        let some = !parts.is_empty();
        let rule = [Part::Space(OVER), Part::Line, Part::Space(UNDER)];
        rule.into_iter()
            .filter(|_| some)
            .chain(parts)
            .collect()
    };
    let more = match <[Part; 1]>::try_from(more) {
        Ok([Part::Each(states)]) => {
            vec![Part::Each(
                states
                    .into_iter()
                    .map(line)
                    .collect(),
            )]
        },
        Ok(one) => line(one.into()),
        Err(more) => line(more),
    };
    head.into_iter()
        .chain(more)
        .collect()
}

/* Utilities for Control */

/// `control` as the ways there are, to be told by the eye and tapped, if it is
/// a button and changes one thing that can be drawn both ways.
fn seen(control: &Control, things: &Things) -> Option<Control> {
    let [was, is] = &control.states[..] else {
        return None;
    };
    let named = |state: &State, label: &str| State {
        label: label.to_owned(),
        ..state.clone()
    };
    let choice = Control {
        states: vec![named(was, BEFORE), named(is, AFTER)],
        look: Look::Choice,
        ..control.clone()
    };
    let applet = Applet {
        parts: vec![Part::Control(choice.clone())],
        ..Applet::default()
    };
    let timed = was
        .says
        .iter()
        .zip(&is.says)
        .all(|(was, is)| match (was.job(), is.job()) {
            (Some(was), Some(is)) => moved(was, is),
            (None, None) => true,
            _ => false,
        });
    let new = was
        .says
        .iter()
        .zip(&is.says)
        .any(|(was, is)| comes(was, is));
    let one = timed && !new;
    (control.look == Look::Button && one && pictured(&applet, things))
        .then_some(choice)
}

/// Whether a tap that takes `was` to `is` adds pages to the library or takes
/// some away, and changes none, which is seen from how it is; or is of its
/// spaces, both ways of which are on one map, or told in a few words.
fn comes(was: &Value, is: &Value) -> bool {
    let (Value::Config(was), Value::Config(is)) = (was, is) else {
        return false;
    };
    if let (Piece::Spaces(_), Piece::Spaces(_)) = (was, is) {
        return true;
    }
    Piece::pages(&[was, is]).is_some_and(|own| own.iter().any(Vec::is_empty))
}

/// Whether job `is` differs from `was` only by when it runs, which both do.
fn moved(was: &Routine, is: &Routine) -> bool {
    was.on.is_some() && is.on.is_some() && was.moved(is) == *is
}

/* Utilities for Told */

/// How `told` is best shown, of which those sides are `missing`: what comes or
/// goes as it is, dashed while it is not there, and what becomes otherwise as
/// it will be. It is `alone` if a tap changes nothing else.
fn shaped((told, missing): &Missing, alone: bool) -> Shape {
    let view = |sight, facet, lines| {
        Part::Shows(View {
            which: told.at.clone(),
            words: false,
            sight,
            facet,
            lines,
        })
    };
    if told
        .spaces()
        .is_some_and(|_| !told.slight())
    {
        return Shape::Drawn(view(Sight::Now, None, 0));
    }
    let [was, is] = &told.states[..] else {
        return Shape::Told(sentence(told, Sight::Now));
    };
    let words = Some(Facet::Words);
    match (was, is) {
        (Value::Config(Piece::Routine(..)), _) => match (was.job(), is.job()) {
            (Some(was), Some(is)) if was.words == is.words => {
                Shape::Told(sentence(told, Sight::Now))
            },
            (Some(_), Some(_)) => {
                let all = missing[..] != [words];
                let facet = words.filter(|_| !all);
                Shape::Wide(view(MADE, facet, OTHER))
            },
            (was, is) => {
                let time = view(Sight::Now, Some(Facet::Time), 0);
                let asked = view(Sight::Now, words, NEW);
                let brief = was.or(is).is_some_and(|job| {
                    let (pace, _) = job.pace(Clock::Full);
                    pace.chars().count() <= BRIEF
                });
                Shape::Wide(beside(vec![time, asked], alone && brief))
            },
        },
        (Value::Entry(..) | Value::Config(Piece::Spaces(_)), _) => {
            Shape::Told(sentence(told, Sight::Now))
        },
        _ => {
            let gone = |pages: usize| pages == 0;
            let pages = told.pages().map(|all| {
                all.iter()
                    .any(|own| gone(own.len()))
            });
            let panels = told.panels().map(|all| {
                all.iter()
                    .any(|own| gone(own.len()))
            });
            let comes = |comes| if comes { Sight::Now } else { MADE };
            let sight = comes(
                pages
                    .or(panels)
                    .unwrap_or_default(),
            );
            Shape::Drawn(view(sight, None, 0))
        },
    }
}

/// How `told` is, or would be, as `sight` has it, in a sentence of the
/// tablet's own.
fn sentence(told: &Told, sight: Sight) -> Part {
    Part::Shows(View {
        which: told.at.clone(),
        words: true,
        sight,
        ..View::default()
    })
}

/* Utilities for Part */

/// `part`, small.
pub(crate) fn small(part: Part) -> Part {
    Part::Group(Group {
        parts: vec![part],
        size: SMALL,
        ..Group::default()
    })
}

/// When a job runs, as wide as that is, and what it asks in the rest of the
/// room; or, unless it is to `fit`, each the same share of it in any bubble.
fn beside(parts: Vec<Part>, fit: bool) -> Part {
    Part::Group(Group {
        place: Some(Place::Middle),
        widths: if fit { vec![0, 100] } else { vec![100, 170] },
        across: true,
        gap: ASIDE,
        parts,
        ..Group::default()
    })
}

/// `shapes` of what `missing` is: a single one as it is, and of several what
/// is drawn side by side, each over its name, and all else one below the
/// other. Nothing is drawn beside what is told, or among too many: then a
/// sentence tells it too.
fn abreast(shapes: Vec<Shape>, missing: &[Missing]) -> Vec<Part> {
    let alone = shapes.len() == 1;
    let told = shapes
        .iter()
        .any(|shape| matches!(shape, Shape::Told(_)));
    let drawn = shapes
        .iter()
        .filter(|shape| matches!(shape, Shape::Drawn(_)))
        .count();
    let plain = told || drawn > MOST;
    let mut across = Vec::new();
    let mut down = Vec::new();
    shapes
        .into_iter()
        .zip(missing)
        .for_each(|(shape, (told, _))| match shape {
            Shape::Drawn(_) | Shape::Told(_) if plain => {
                down.push(sentence(told, MADE));
            },
            Shape::Wide(part) if alone => down.push(part),
            Shape::Wide(part) => {
                let gap = (!down.is_empty()).then_some(Part::Space(UNDER));
                let named = [label(&told.name), Part::Space(TIGHT), part];
                down.extend(gap.into_iter().chain(named));
            },
            Shape::Drawn(part) | Shape::Told(part) if drawn > 1 => {
                across.push(middle(vec![part, label(&told.name)]));
            },
            Shape::Drawn(part) | Shape::Told(part) => {
                across.push(middle(vec![part]));
            },
        });
    let row = match across.len() {
        0 | 1 => across,
        _ => vec![Part::Group(Group {
            place: Some(Place::End),
            parts: across,
            across: true,
            gap: ASIDE,
            ..Group::default()
        })],
    };
    let between =
        (!row.is_empty() && !down.is_empty()).then_some(Part::Space(UNDER));
    row.into_iter()
        .chain(between)
        .chain(down)
        .collect()
}

/// `parts`, on one centre.
fn middle(parts: Vec<Part>) -> Part {
    Part::Group(Group {
        place: Some(Place::Middle),
        parts,
        ..Group::default()
    })
}

/// What something is called, next to it.
fn label(name: &str) -> Part {
    Part::Label(Label {
        words: name.to_owned(),
        strong: false,
        quiet: true,
        size: SMALL,
    })
}
