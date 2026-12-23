//! # Agent Settings Module
//!
//! The Agent pane: which model new questions start with, how hard it thinks,
//! how large its answers are set, and what it has cost.

use std::hash::Hash;

use stepanova_core::profile;
use stepanova_core::profile::Size;
use stepanova_core::session::Effort;
use stepanova_core::session::Tier;
use stepanova_core::wire::AgentState;
use stepanova_core::wire::Spent;
use stepanova_core::wire::TierCost;

use crate::canvas::session::sample;
use crate::settings::jobs;
use crate::settings::jobs::Job;
use crate::settings::panes::Id;
use crate::settings::panes::LEFT;
use crate::settings::panes::label;
use crate::settings::panes::rule;
use crate::ui::flow::Mark;
use crate::ui::geom::Area;
use crate::ui::scene::Align;
use crate::ui::scene::Look;
use crate::ui::scene::Scene;
use crate::ui::token::BODY;
use crate::ui::token::BODY_STRONG;
use crate::ui::token::DISPLAY;
use crate::ui::token::LINE_DEFAULT;
use crate::ui::token::LINE_STRONG;
use crate::ui::token::PAPER;
use crate::ui::token::RADIUS_L;
use crate::ui::token::RADIUS_M;
use crate::ui::token::SMALL;
use crate::ui::token::STROKE_CHOSEN;
use crate::ui::token::STROKE_DEFAULT;
use crate::ui::token::TEXT_PRIMARY;
use crate::ui::token::TEXT_SECONDARY;
use crate::ui::token::Type;
use crate::ui::widget;

/* CONSTANTS */

/// The answer whose top shows how large answers are set.
const SAMPLE: &str = "Add up the odd numbers in order and you always reach a \
    square: 1, then 1 + 3 = 4, then 4 + 5 = 9. Each new odd number wraps the \
    square before it in one more row and one more column, and the corner they \
    share makes the count odd. The picture proves it for every size at once: \
    a square of side n holds n such bent strips, one inside the other, and \
    the outermost is 2n − 1 long. The same trick works in three dimensions, \
    where the strips become shells and their sizes add up to cubes. Four \
    dimensions work too, though nobody can draw them: count the corners, \
    then the edges, then the faces, and see that nothing is left over.";
/// How much of that answer's sheet shows, how far in it is, how far in it
/// its words are, and how much more of it is drawn, to be covered.
const PEEK: i32 = 236;
const INSET: i32 = 40;
const WITHIN: i32 = 44;
const UNDER: i32 = 96;
/// The height of a model's row, and how far its ring goes past the pane.
const ROW: i32 = 84;
const REACH: i32 = 24;
/// The height of a row of choices, of a row of what was spent, of all that
/// was, and of the limit for each day.
const CHOICES: i32 = 97;
const SPENT: i32 = 52;
const TOTAL: i32 = 104;
const LIMIT: i32 = 126;
/// The height of a rule across the pane.
const RULE: i32 = 50;
/// How many scheduled jobs show at the least, if there are as many, rather
/// than the sample.
const FEW: usize = 3;
/// Where a model's name starts, and how wide what it writes costs.
const NAME: i32 = 200;
const PRICE: i32 = 170;

/* ENUMERATIONS */

/// How far back the Agent pane counts what was spent, in days of the
/// server's (UTC).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum Period {
    /// Today.
    Today,
    /// This month.
    #[default]
    Month,
}

/* IMPLEMENTATIONS */

impl Period {
    /// What `tier` cost in it.
    fn of(self, tier: &TierCost) -> Spent {
        match self {
            Period::Month => tier.month,
            Period::Today => tier.today,
        }
    }
}

/// Adds the pane from `y` down to `floor`, up to `right`: what new questions
/// start with and how large answers are, as `chosen`; page `page` of the
/// scheduled `jobs`; and, once the server has told of its `agent`, what that
/// cost in `period`, and what answers there. Where the jobs would lack room,
/// the sample of an answer is left out.
pub(super) fn view<I>(
    scene: &mut Scene<I>,
    ((y, floor), right): ((i32, i32), i32),
    chosen: &profile::Settings,
    (agent, period): (Option<&AgentState>, Period),
    (jobs, page): (&[Job], usize),
) where
    I: Copy + Eq + Hash + From<Id>,
{
    let pane = Id::Pane.into();
    let costs = agent.map_or(&[][..], |agent| &agent.tiers[..]);
    let y = models(scene, (y, right), chosen.asks.tier, costs);
    let efforts = Effort::ALL.map(|effort| {
        let on = effort == chosen.asks.effort;
        (
            Id::Effort(effort).into(),
            titled(effort.name()),
            on,
        )
    });
    choices(scene, (y, right), "Effort", &efforts);
    let y = rule(scene, pane, (y + CHOICES, right));
    let sizes = [
        (Size::Small, "Small"),
        (Size::Medium, "Medium"),
        (Size::Large, "Large"),
    ]
    .map(|(size, name)| {
        let on = size == chosen.answers;
        (Id::Letter(size).into(), name.to_owned(), on)
    });
    choices(scene, (y, right), "Text size", &sizes);
    let foot = floor - agent.map_or(0, |agent| bill(agent, period));
    let y = y + CHOICES;
    let y = match jobs {
        [] => sheet(scene, (y + 16, right), chosen.answers) + 32,
        jobs => {
            let room = foot - (y + 16 + PEEK + 32);
            let y = match room < jobs::tall(jobs.len().min(FEW)) {
                false => sheet(scene, (y + 16, right), chosen.answers) + 32,
                true => rule(scene, pane, (y, right)),
            };
            let room = ((y, foot), right);
            let y = jobs::view(scene, room, jobs, page);
            rule(scene, pane, (y, right))
        },
    };
    let Some(agent) = agent else {
        return;
    };
    let y = spent(scene, (y, right), agent, period);
    let y = rule(scene, pane, (y, right));
    fact(scene, (y, right), "Answered by", &agent.program);
}

/// How much room what `agent` cost in `period`, and what answers, takes.
fn bill(agent: &AgentState, period: Period) -> i32 {
    let some = agent
        .tiers
        .iter()
        .filter(|cost| period.of(cost).micros > 0)
        .count() as i32;
    let limit = agent.daily.map_or(0, |_| LIMIT);
    2 * RULE + TOTAL + some * SPENT + limit + CHOICES
}

/// The models a question may be put to, from `y` down: a row for each tier,
/// the `chosen` one ringed, with the model it is, and what that costs or why
/// it does not answer, as `costs` has it. Returns where they end.
fn models<I>(
    scene: &mut Scene<I>,
    (y, right): (i32, i32),
    chosen: Tier,
    costs: &[TierCost],
) -> i32
where
    I: Copy + Eq + Hash + From<Id>,
{
    let pane = Id::Pane.into();
    label(scene, pane, y, 60, "Model");
    if costs
        .iter()
        .any(|cost| cost.price.is_some())
    {
        let unit = "per million tokens";
        end(scene, pane, (right, y + 16), unit, SMALL);
    }
    let top = y + 72;
    Tier::ALL
        .into_iter()
        .zip(0..)
        .for_each(|(tier, n)| {
            let cost = costs
                .iter()
                .find(|cost| cost.tier == tier);
            let row = (top + ROW * n, right);
            model(scene, row, (tier, tier == chosen), cost);
        });
    top + ROW * Tier::ALL.len() as i32 + 8
}

/// The row of the model of `tier`, `on` if it is the one chosen, at `y`: its
/// name, and what it costs or why it does not answer, if `cost` is known.
fn model<I>(
    scene: &mut Scene<I>,
    (y, right): (i32, i32),
    (tier, on): (Tier, bool),
    cost: Option<&TierCost>,
) where
    I: Copy + Eq + Hash + From<Id>,
{
    let id = Id::Tier(tier).into();
    let wide = right - LEFT + 2 * REACH;
    if on {
        let ringed = Area::sized(LEFT - REACH, y + 4, wide, ROW - 8);
        let ring = Look::ring(LINE_STRONG, STROKE_CHOSEN, RADIUS_M);
        scene.push(id, ringed, ring);
    }
    scene.target(id, Area::sized(LEFT - REACH, y, wide, ROW));
    let y = y + (ROW - 36) / 2;
    let kind = if on { BODY_STRONG } else { BODY };
    let at = Area::sized(LEFT, y, NAME, 36);
    let name = titled(tier.name());
    widget::text(scene, id, at, &name, kind, TEXT_PRIMARY);
    let Some(cost) = cost else {
        return;
    };
    let at = Area::sized(LEFT + NAME, y, 320, 36);
    widget::text(scene, id, at, &cost.name, BODY, TEXT_PRIMARY);
    match (cost.allowed, cost.up, cost.price) {
        (Some(false), ..) => {
            end(scene, id, (right, y), "Not on this key", BODY);
        },
        (_, false, _) => {
            end(scene, id, (right, y), "Failed last time", BODY);
        },
        (_, _, Some((read, written))) => {
            let read = format!("{} in", price(read));
            let written = format!("{} out", price(written));
            end(scene, id, (right - PRICE, y), &read, BODY);
            end(scene, id, (right, y), &written, BODY);
        },
        (_, _, None) => {},
    }
}

/// The top of a sheet with an answer in letters of `size`, from `y` down,
/// going under the rule that ends it: what is no button does not look like
/// one. Returns where it ends.
fn sheet<I>(scene: &mut Scene<I>, (y, right): (i32, i32), size: Size) -> i32
where
    I: Copy + Eq + Hash + From<Id>,
{
    let pane = Id::Pane.into();
    let (x, wide) = (LEFT + INSET, right - LEFT - 2 * INSET);
    let whole = Area::sized(x, y, wide, PEEK + UNDER);
    let ring = Look::ring(LINE_DEFAULT, STROKE_DEFAULT, RADIUS_L);
    scene.push(pane, whole, ring);
    let corner = (x + WITHIN, y + WITHIN - 8);
    sample(SAMPLE, size, wide - 2 * WITHIN)
        .marks
        .into_iter()
        .for_each(|mark| words(scene, pane, corner, mark));
    let under = Area::sized(x, y + PEEK, wide, UNDER);
    scene.push(pane, under, Look::fill(PAPER, 0.0));
    let line = Area::sized(LEFT, y + PEEK, right - LEFT, 2);
    widget::divider(scene, pane, line);
    y + PEEK
}

/// Draws `mark`, if it is of text that shows on the sheet, from the corner
/// `x`, `y` of its text.
fn words<I>(scene: &mut Scene<I>, id: I, (x, y): (i32, i32), mark: Mark)
where
    I: Copy + Eq + Hash,
{
    let Mark::Text { path, line, at, .. } = mark else {
        return;
    };
    if line.0 as i32 > PEEK - WITHIN {
        return;
    }
    let bounds = path.bounds();
    let at = Area::sized(
        x + at.0.round() as i32,
        y + at.1.round() as i32,
        bounds.width().ceil() as i32 + 1,
        bounds.height().ceil() as i32 + 1,
    );
    let look = Look::Path {
        color: TEXT_PRIMARY,
        scale: 1.0,
        path,
    };
    scene.push(id, at, look);
}

/// What `agent` has cost in `period`, from `y` down: all of it, then each
/// model that cost anything; and, if the server has a limit for each day,
/// how much of it is used. Returns where it ends.
fn spent<I>(
    scene: &mut Scene<I>,
    (y, right): (i32, i32),
    agent: &AgentState,
    period: Period,
) -> i32
where
    I: Copy + Eq + Hash + From<Id>,
{
    let pane = Id::Pane.into();
    let periods = [
        (Period::Today, "Today"),
        (Period::Month, "This month"),
    ]
    .map(|(each, name)| (Id::Period(each).into(), name, each == period));
    widget::choices(scene, (right, y + 16), &periods);
    let tokens = |period: Period| -> u64 {
        agent
            .tiers
            .iter()
            .map(|cost| period.of(cost).tokens)
            .sum()
    };
    let costs = agent
        .tiers
        .iter()
        .map(|cost| (cost.name.as_str(), period.of(cost).micros));
    let all: u64 = costs
        .clone()
        .map(|(_, micros)| micros)
        .sum();
    let all = dollars(all);
    let wide = widget::measure(&all, DISPLAY);
    let at = Area::sized(LEFT, y + 14, wide, 68);
    widget::text(scene, pane, at, &all, DISPLAY, TEXT_PRIMARY);
    let of = format!("{} tokens", amount(tokens(period)));
    let at = Area::sized(LEFT + wide + 20, y + 39, 300, 36);
    widget::text(scene, pane, at, &of, BODY, TEXT_SECONDARY);
    let y = costs
        .filter(|(_, micros)| *micros > 0)
        .fold(y + TOTAL, |y, (name, micros)| {
            let at = Area::sized(LEFT, y + 8, 500, 36);
            widget::text(scene, pane, at, name, BODY, TEXT_PRIMARY);
            end(
                scene,
                pane,
                (right, y + 8),
                &dollars(micros),
                BODY,
            );
            y + SPENT
        });
    let Some(daily) = agent.daily else {
        return y;
    };
    let today = tokens(Period::Today);
    let says = format!("{} of {} tokens", amount(today), amount(daily));
    fact(scene, (y, right), "Daily limit", &says);
    let wide = right - LEFT;
    let filled = wide as u64 * today.min(daily) / daily.max(1);
    widget::meter(scene, pane, (LEFT, y + 80, wide), filled as i32);
    y + LIMIT
}

/// A row of `options` called `name`, at `y`, ending at `right`.
fn choices<I>(
    scene: &mut Scene<I>,
    (y, right): (i32, i32),
    name: &str,
    options: &[(I, String, bool)],
) where
    I: Copy + Eq + Hash + From<Id>,
{
    label(scene, Id::Pane.into(), y, CHOICES, name);
    let options: Vec<(I, &str, bool)> = options
        .iter()
        .map(|(id, name, on)| (*id, name.as_str(), *on))
        .collect();
    widget::choices(scene, (right, y + 16), &options);
}

/// A row at `y` saying that what is called `name` is `value`, which ends at
/// `right`.
fn fact<I>(
    scene: &mut Scene<I>,
    (y, right): (i32, i32),
    name: &str,
    value: &str,
) where
    I: Copy + Eq + Hash + From<Id>,
{
    let pane = Id::Pane.into();
    label(scene, pane, y, CHOICES, name);
    end(scene, pane, (right, y + 30), value, BODY);
}

/// `text` in grey, ending at `right`, its line from `y` down.
fn end<I>(
    scene: &mut Scene<I>,
    id: I,
    (right, y): (i32, i32),
    text: &str,
    kind: Type,
) where
    I: Copy + Eq + Hash,
{
    let look = Look::label(text, kind, TEXT_SECONDARY, Align::End);
    scene.push(id, Area::sized(right - 500, y, 500, 36), look);
}

/// `name` as a choice is written, its first letter large.
fn titled(name: &str) -> String {
    let mut letters = name.chars();
    let first = letters
        .next()
        .map(|c| c.to_ascii_uppercase());
    first
        .into_iter()
        .chain(letters)
        .collect()
}

/// `tokens` in short: "1.2 M", "40 k", or "900".
fn amount(tokens: u64) -> String {
    match tokens {
        100_000.. => format!("{:.1} M", tokens as f64 / 1e6),
        1_000.. => format!("{} k", tokens / 1_000),
        _ => tokens.to_string(),
    }
}

/// `micros`, in millionths of a dollar, as what was spent: to the cent, but
/// never as nothing if it is something.
fn dollars(micros: u64) -> String {
    match micros {
        1..10_000 => "< $0.01".to_owned(),
        _ => format!("${:.2}", micros as f64 / 1e6),
    }
}

/// `micros`, in millionths of a dollar, as a price: whole dollars without
/// cents.
fn price(micros: u64) -> String {
    match micros % 1_000_000 {
        0 => format!("${}", micros / 1_000_000),
        _ => dollars(micros),
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn tokens_and_dollars_are_told_in_short() {
        assert_eq!(dollars(0), "$0.00");
        assert_eq!(dollars(4_000), "< $0.01");
        assert_eq!(dollars(1_236_000), "$1.24");
        assert_eq!(price(4_000_000), "$4");
        assert_eq!(price(100_000), "$0.10");
        assert_eq!(amount(1_234_567), "1.2 M");
        assert_eq!(amount(400_000), "0.4 M");
        assert_eq!(amount(40_500), "40 k");
        assert_eq!(amount(900), "900");
    }
}
