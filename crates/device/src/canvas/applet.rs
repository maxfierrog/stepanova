//! # Applet Module
//!
//! An interactive bubble laid out: its text as an answer's is, and all else
//! in the interface's own type and shapes, sized with the text. A button
//! stands at the end of the line that says what it is for, dark while it
//! offers something, and outlined once all it does is take that back.
//!
//! Where all else stands is the bubble's own to say: its parts are in groups,
//! across or down, within one another, and any may be a view of what it
//! changes. What such a view shows is the tablet's to draw, and not the
//! agent's, which could mislead; and what a control would change outside the
//! bubble always shows. If no part shows what a tap would bring, the tablet
//! has it under the control, arranged in groups and views like any other.
//! Options to choose from are drawn too, where what they make can be. A thing
//! changed since is told as such, and a control whose things all were does
//! nothing. Positions are in the pixels of the answers' layout, from the
//! bubble's text corner; the session scales them with the view.

use std::collections::BTreeMap;
use std::iter;
use std::mem;

use stepanova_core::applet::Applet;
use stepanova_core::applet::Control;
use stepanova_core::applet::Group;
use stepanova_core::applet::Look as Shown;
use stepanova_core::applet::Part;
use stepanova_core::applet::Place;
use stepanova_core::applet::Sight;
use stepanova_core::applet::Told;
use stepanova_core::applet::UNDO;
use stepanova_core::applet::Value;
use stepanova_core::applet::View;
use stepanova_core::config::Piece;
use stepanova_core::hash::DocID;
use stepanova_core::profile::Clock;
use stepanova_core::profile::Hand;
use stepanova_core::richtext::Block;
use stepanova_core::richtext::Inline;
use stepanova_core::routine::Routine;
use stepanova_core::session::Effort;
use stepanova_core::session::Params;
use stepanova_core::session::Tier;

use crate::canvas::exhibit::Exhibit;
use crate::canvas::exhibit::side;
use crate::canvas::laid::CORNER;
use crate::canvas::laid::FINE;
use crate::canvas::laid::Frame;
use crate::canvas::laid::LINE;
use crate::canvas::laid::Laid;
use crate::canvas::laid::Lit;
use crate::canvas::laid::REGULAR;
use crate::canvas::laid::Room;
use crate::canvas::laid::STRONG;
use crate::canvas::laid::beside;
use crate::canvas::laid::inner;
use crate::canvas::laid::span;
use crate::canvas::object::Kit;
use crate::canvas::object::Object;
use crate::canvas::object::object;
use crate::ui::icon::Icon;
use crate::ui::scene::Align;
use crate::ui::scene::Look;
use crate::ui::token::ICON_INVERSE;
use crate::ui::token::LINE_DEFAULT;
use crate::ui::token::LINE_STRONG;
use crate::ui::token::PAPER;
use crate::ui::token::STROKE_CHOSEN;
use crate::ui::token::STROKE_DEFAULT;
use crate::ui::token::TEXT_DISABLED;
use crate::ui::token::TEXT_PRIMARY;
use crate::ui::token::TEXT_SECONDARY;
use crate::ui::token::Type;
use crate::ui::widget::wrap;

/* CONSTANTS */

/// The sizes below are in ems of the text, as an answer's are.
///
/// The gap between parts, one above the other and side by side, and between
/// what stands in a box and its outline.
const GAP: f32 = 1.3;
const ASIDE: f32 = 1.6;
const INSET: f32 = 1.1;
/// The gap between columns, and how narrow one may be, or all go one below
/// the other.
const APART: f32 = 2.4;
const LEAST: f32 = 5.0;
/// The least room words have beside controls, or all go one below the other;
/// and up to how tall a row has its parts at one another's middle.
const ROOM: f32 = 7.0;
const TALL: f32 = 6.0;
/// How tall a button is, and how much wider than its words.
const BUTTON: f32 = 2.7;
const PAD: f32 = 2.4;
/// How tall an option is, the gap between two, and how much wider than its
/// words one is.
const CHIP: f32 = 2.4;
const BETWEEN: f32 = 0.5;
const ROUND: f32 = 1.8;
/// A switch, across and down.
const SWITCH: (f32, f32) = (3.0, 1.7);
/// A box to tick.
const BOX: f32 = 1.5;
/// The knob of a slider, how tall its row is, and how thick its track.
const KNOB: f32 = 1.3;
const TRACK: f32 = 2.4;
const THICK: f32 = 0.14;
/// The gap above what tells more of the part over it, above what is drawn,
/// and above what tells of another thing.
const UNDER: f32 = 0.7;
const CLEAR: f32 = 1.1;
const NEXT: f32 = 1.9;
/// How large the words a bubble begins with are.
const TITLE: f32 = 1.12;
/// The dot before what an option drawn is called.
const DOT: f32 = 1.0;
/// How many lines the words of a control take at most.
const LINES: usize = 4;
/// How many options are drawn side by side at most.
const TILES: usize = 4;
/// More room than anything needs.
const PLENTY: f32 = 1e6;

/// Parts of the configuration that tell how a bubble shows things: the hours,
/// the side panels are on, and the model asked where nothing else is said.
/// What each is here says nothing.
pub(crate) const MANNERS: [Value; 4] = [
    Value::Config(Piece::Effort(Effort::Medium)),
    Value::Config(Piece::Tier(Tier::Balanced)),
    Value::Config(Piece::Clock(Clock::Full)),
    Value::Config(Piece::Hand(Hand::Right)),
];

/* TYPE ALIASES */

/// A state of a control, both by their numbers.
pub(crate) type Choice = (u16, u16);

/// What a button reads, the state a tap goes on to, if one does, and whether
/// that is something it offers.
type Face = (String, Option<usize>, bool);

/* API STRUCTURES */

/// How things are that the interactive bubbles of a session are of, and
/// what the documents among them are called.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Things {
    pub(crate) titles: BTreeMap<DocID, String>,
    pub(crate) values: Vec<Value>,
}

/* STRUCTURES */

/// Lays out an applet: `count` controls of it are numbered so far, and what
/// it sets of states and of what changes is of control `about`. Of what the
/// first changes, the things that have the places `shown` have parts that
/// show what a tap would bring; `spoken` is whether no other says how things
/// are. What it sets stands out as `lit` does, and keeps to `place`; `slim`
/// is whether the last of it stands in the middle of its room, and `bare`
/// whether it is in a box.
struct Setter<'a> {
    place: Option<Place>,
    applet: &'a Applet,
    things: &'a Things,
    shown: Vec<u16>,
    spoken: bool,
    about: usize,
    count: u16,
    slim: bool,
    bare: bool,
    laid: Laid,
    lit: Lit,
    em: f32,
}

/* IMPLEMENTATIONS */

impl Things {
    /// How the thing `value` is of is, if it is known.
    pub(crate) fn now(&self, value: &Value) -> Option<Value> {
        self.values
            .iter()
            .find(|known| known.of(value))
            .cloned()
    }

    /// Those of what `applet` is of, and of what any is told by.
    pub(super) fn of(&self, applet: &Applet) -> Things {
        let values: Vec<&Value> = applet
            .values()
            .into_iter()
            .chain(&MANNERS)
            .collect();
        Things {
            titles: values
                .iter()
                .filter_map(|value| {
                    let doc = value.doc()?;
                    Some((doc, self.titles.get(&doc)?.clone()))
                })
                .collect(),
            values: values
                .iter()
                .filter_map(|value| self.now(value))
                .collect(),
        }
    }
}

/// `applet` laid out `wide` pixels wide, its text `em` pixels to the em,
/// things being as `things` say.
pub(super) fn lay(
    applet: &Applet,
    things: &Things,
    (wide, em): (f32, f32),
) -> Laid {
    let mut setter = Setter {
        laid: Laid::default(),
        shown: Vec::new(),
        place: None,
        spoken: true,
        slim: false,
        bare: false,
        lit: Lit::Is,
        about: 0,
        count: 0,
        applet,
        things,
        em,
    };
    let seen = setter.seen(applet.parts.iter());
    setter.shown = setter.covered(&seen);
    setter.spoken = !seen
        .iter()
        .any(|part| matches!(part, Part::Each(_)));
    let height = setter.stack(&applet.parts, (0.0, 0.0, wide));
    Laid {
        height,
        ..setter.laid
    }
}

impl Setter<'_> {
    /// How the thing `value` is of is now.
    fn now(&self, value: &Value) -> Option<Value> {
        self.applet
            .now(value, &|value| self.things.now(value))
    }

    /// How the tablet is set that shows it.
    fn kit(&self) -> Kit {
        let [.., clock, hand] = MANNERS.map(|of| self.now(&of));
        Kit {
            clock: match clock {
                Some(Value::Config(Piece::Clock(clock))) => clock,
                _ => Clock::default(),
            },
            hand: match hand {
                Some(Value::Config(Piece::Hand(hand))) => hand,
                _ => Hand::default(),
            },
            bare: self.bare,
            em: self.em,
        }
    }

    /// The model the tablet asks anything by, and how hard that thinks, as
    /// far as is known.
    fn usual(&self) -> Option<Params> {
        let [effort, tier, ..] = MANNERS.map(|of| self.now(&of));
        match (effort?, tier?) {
            (
                Value::Config(Piece::Effort(effort)),
                Value::Config(Piece::Tier(tier)),
            ) => Some(Params { effort, tier }),
            _ => None,
        }
    }

    /// What shows a change in a room `wide` pixels wide.
    fn exhibit(&self, wide: f32) -> Exhibit<'_> {
        Exhibit {
            titles: &self.things.titles,
            usual: self.usual(),
            spoken: self.spoken,
            place: self.place,
            kit: self.kit(),
            wide,
        }
    }

    /// The state that holds of the control its parts are about, if one does.
    fn chosen(&self) -> Option<usize> {
        self.applet
            .controls()
            .get(self.about)?
            .chosen(&|value| self.now(value))
    }

    /// Whether `part` shows.
    fn shows(&self, part: &Part) -> bool {
        let Part::While(values, _) = part else {
            return true;
        };
        self.applet
            .is(values, &|value| self.things.now(value))
    }

    /// Those of `parts` that show, each followed by what it holds.
    fn seen<'p>(&self, parts: impl Iterator<Item = &'p Part>) -> Vec<&'p Part> {
        let chosen = self.chosen();
        parts
            .filter(|part| self.shows(part))
            .flat_map(|part| {
                let within = match (part, chosen) {
                    (Part::Each(states), Some(chosen)) => states
                        .get(chosen)
                        .into_iter()
                        .flatten()
                        .collect(),
                    (Part::Each(_), None) => Vec::new(),
                    _ => part.parts(),
                };
                let within = self.seen(within.into_iter());
                iter::once(part).chain(within)
            })
            .collect()
    }

    /// The places of what the first control changes of which a part among
    /// `seen` shows what a tap would bring: one that is of every state, or of
    /// all there are but the first. That only the first is shown is no word
    /// of what would be.
    fn covered(&self, seen: &[&Part]) -> Vec<u16> {
        let applet = self.applet;
        let count = applet
            .controls()
            .first()
            .map_or(0, |control| control.states.len());
        let views: Vec<&View> = seen
            .iter()
            .filter_map(|part| match part {
                Part::Shows(view) => Some(view),
                _ => None,
            })
            .collect();
        let sights = |at: u16| {
            views
                .iter()
                .filter(move |view| view.which.contains(&at))
                .map(|view| view.sight)
        };
        views
            .iter()
            .flat_map(|view| &view.which)
            .copied()
            .filter(|at| {
                let whole =
                    sights(*at).any(|sight| !matches!(sight, Sight::State(_)));
                whole
                    || (1..count).all(|n| {
                        sights(*at).any(|sight| sight == Sight::State(n as u16))
                    })
            })
            .collect()
    }

    /// Sets `parts` one below the other, those not shown taking no room: the
    /// foot of the last.
    fn stack(&mut self, parts: &[Part], (x, y, wide): Room) -> f32 {
        let em = self.em;
        let (_, foot) = parts.iter().enumerate().fold(
            (None, y),
            |(above, foot): (Option<&Part>, f32), (n, part)| {
                let gap = above.map_or(0.0, |above| {
                    apart(self.end(above, true), self.end(part, false))
                });
                let top = foot + gap * em;
                if matches!(part, Part::Caption(_)) && !self.slim {
                    self.slim = self.heads(&parts[n..], wide);
                }
                let end = self.part(part, (x, top, wide));
                match end > top {
                    true => (Some(part), end),
                    false => (above, foot),
                }
            },
        );
        foot
    }

    /// What of `part` shows first, or `last`, if it is of a few states.
    fn end<'p>(&self, part: &'p Part, last: bool) -> &'p Part {
        let Part::Each(states) = part else {
            return part;
        };
        let parts = self
            .chosen()
            .and_then(|chosen| states.get(chosen));
        parts
            .and_then(|parts| match last {
                false => parts.first(),
                true => parts.last(),
            })
            .map_or(part, |part| self.end(part, last))
    }

    /// Whether `parts` are captions over a view that stands in the middle of
    /// a room `wide` pixels wide.
    fn heads(&mut self, parts: &[Part], wide: f32) -> bool {
        let next = parts
            .iter()
            .map(|part| self.end(part, false))
            .find(|part| !matches!(part, Part::Caption(_)));
        let Some(Part::Shows(view)) = next else {
            return false;
        };
        self.apart(|setter| setter.view(view, (0.0, 0.0, wide)));
        mem::take(&mut self.slim)
    }

    /// Sets `part`: its foot, or the top of its room if it is not shown.
    fn part(&mut self, part: &Part, room: Room) -> f32 {
        let (x, y, wide) = room;
        match part {
            Part::While(..) if !self.shows(part) => {
                self.count += part.controls().len() as u16;
                y
            },
            Part::While(_, parts) => self.stack(parts, room),
            Part::Each(states) => self.state(states, room),
            Part::Control(control) => {
                self.slim = false;
                let number = self.count;
                let foot = self.control(control, room);
                self.under((number, control), (x, foot, wide))
            },
            Part::Caption(words) => {
                let kind = Type::new(FINE * self.em, REGULAR);
                let middle = self.slim.then_some(Place::Middle);
                let place = self.place.or(middle);
                let align = side(place.unwrap_or(Place::Start));
                let hand = (kind, TEXT_SECONDARY, align);
                self.laid
                    .say(words, (hand, usize::MAX), room)
            },
            Part::Text(blocks) if self.asked(blocks) => y,
            Part::Text(blocks) => self.text(blocks, room),
            Part::Row(parts) => self.row(parts, room),
            Part::Shows(view) => self.view(view, room),
            Part::Group(group) => {
                let (laid, edge) = self.grouped(group, wide);
                let tall = laid.height;
                let frame = (x, y, wide, tall);
                if tall > 0.0 {
                    self.framed((laid, edge), frame, 0.0);
                }
                y + tall
            },
        }
    }

    /// Sets `blocks`, a figure in the middle, and all else where its parts
    /// are kept to, a paragraph under what is in the middle there too: their
    /// foot.
    fn text(&mut self, blocks: &[Block], (x, y, wide): Room) -> f32 {
        let mut laid = Laid::default();
        let foot = laid.text(blocks, (self.lit, self.em), (0.0, 0.0, wide));
        let rest = (wide - laid.reach()).max(0.0);
        let drawn = blocks.iter().all(figure);
        let under = self.slim && matches!(blocks, [Block::Para(_)]);
        self.slim = drawn || under;
        let left = match self.place {
            _ if drawn => 0.0,
            None if under => rest / 2.0,
            Some(Place::Middle) => rest / 2.0,
            None | Some(Place::Start) => 0.0,
            Some(Place::End) => rest,
        };
        self.laid.add(laid, (x + left, y));
        y + foot
    }

    /// Sets that of `states` which holds, by the control they are of: its
    /// foot.
    fn state(&mut self, states: &[Vec<Part>], room: Room) -> f32 {
        let chosen = self.chosen();
        states
            .iter()
            .enumerate()
            .fold(room.1, |foot, (n, parts)| {
                if chosen == Some(n) {
                    return self.stack(parts, room);
                }
                let skipped = parts.iter().map(Part::controls);
                self.count += skipped
                    .map(|all| all.len() as u16)
                    .sum::<u16>();
                foot
            })
    }

    /// Has `view` in `room`: its foot. What the tablet has an arrangement of
    /// its own for is that.
    fn view(&mut self, view: &View, (x, y, wide): Room) -> f32 {
        let applet = self.applet;
        let controls = applet.controls();
        let Some(control) = controls.get(self.about) else {
            return y;
        };
        let told = narrowed(control.told(&|value| self.now(value)), view);
        let under = self.slim && view.words;
        let middle = under.then_some(Place::Middle);
        let exhibit = Exhibit {
            place: self.place.or(middle),
            ..self.exhibit(wide)
        };
        let usual = match view.sight {
            _ if view.words => false,
            Sight::Both => !told
                .iter()
                .all(|told| exhibit.whole(told)),
            sight => sight == Sight::Usual,
        };
        if usual {
            let parts = exhibit.arranged(&told);
            return self.stack(&parts, (x, y, wide));
        }
        let parts = match view.words {
            true => Vec::new(),
            false => exhibit.abreast(&told, view.sight),
        };
        if !parts.is_empty() {
            return self.stack(&parts, (x, y, wide));
        }
        let laid = exhibit.seen(&told, view);
        let foot = y + laid.height;
        let (left, right) = (laid.start(), wide - laid.reach());
        let drawn = laid.texts().next().is_none()
            && !told
                .iter()
                .any(|told| exhibit.timed(told));
        self.slim = under
            || !view.words
                && self.place.is_none()
                && told
                    .iter()
                    .all(|told| told.docs.is_empty())
                && (left - right).abs() < self.em
                && (drawn || left > self.em / 2.0);
        self.laid.add(laid, (x, y));
        foot
    }

    /// Lays out by itself what `set` sets, from the corner on, and as tall as
    /// it says.
    fn apart(&mut self, set: impl FnOnce(&mut Self) -> f32) -> Laid {
        let before = mem::take(&mut self.laid);
        let height = set(self);
        let laid = mem::replace(&mut self.laid, before);
        Laid { height, ..laid }
    }

    /// `part` laid out by itself `wide` pixels wide, from the corner on, and
    /// the outline it is to have around it, if it is to have one.
    fn cell(&mut self, part: &Part, wide: f32) -> (Laid, Option<Lit>) {
        let room = (0.0, 0.0, wide);
        self.slim = false;
        match part {
            Part::Group(group) => self.grouped(group, wide),
            part => (self.apart(|setter| setter.part(part, room)), None),
        }
    }

    /// `group` laid out by itself in the same way.
    fn grouped(&mut self, group: &Group, wide: f32) -> (Laid, Option<Lit>) {
        let of = group
            .of
            .map(|n| Lit::is(self.chosen() == Some(usize::from(n))));
        let inset = if group.boxed { INSET * self.em } else { 0.0 };
        let room = (inset, inset, wide - 2.0 * inset);
        let lit = of.unwrap_or(self.lit);
        let lit = mem::replace(&mut self.lit, lit);
        let place = match group.across {
            true => self.place,
            false => group.place.or(self.place),
        };
        let place = mem::replace(&mut self.place, place);
        let bare = self.bare;
        self.bare |= group.boxed;
        self.slim = false;
        let laid = self.apart(|setter| {
            let foot = match group.across {
                true => setter.abreast(group, room),
                false => setter.stack(&group.parts, room),
            };
            if foot > inset { foot + inset } else { 0.0 }
        });
        (self.lit, self.place, self.bare) = (lit, place, bare);
        self.slim &= !group.boxed;
        let edge = group
            .boxed
            .then_some(of.unwrap_or(Lit::Not));
        (laid, edge)
    }

    /// Adds a cell in `frame`, its outline around all of that, and what it
    /// holds `down` from the top.
    fn framed(
        &mut self,
        (laid, edge): (Laid, Option<Lit>),
        frame: Frame,
        down: f32,
    ) {
        if let Some(edge) = edge {
            self.laid
                .put(edge.edge(CORNER * self.em), frame);
        }
        self.laid
            .add(laid, (frame.0, frame.1 + down));
    }

    /// Sets the parts of `group` side by side, each as wide as its share, or
    /// one below the other if that is too narrow: the foot of the tallest.
    /// One that shows nothing keeps its place, so that none moves by a tap.
    /// Boxes are as tall as the tallest; what stands in the others keeps to
    /// the height the group says, or, of several texts, to the top, and else
    /// to the middle. A drawing that would stand in the middle of its cell
    /// stands at the edge of the row, if it is there, beside words.
    fn abreast(&mut self, group: &Group, (x, y, wide): Room) -> f32 {
        let gap = APART * self.em;
        let count = group.parts.len();
        let rest = wide - gap * count.saturating_sub(1) as f32;
        let shares: Vec<f32> = match group.shares.len() == count {
            true => group
                .shares
                .iter()
                .map(|share| f32::from(*share).max(1.0))
                .collect(),
            false => vec![1.0; count],
        };
        let whole: f32 = shares.iter().sum();
        let wides = shares
            .iter()
            .map(|share| rest * share / whole);
        if wides
            .clone()
            .any(|own| own < LEAST * self.em)
        {
            return self.stack(&group.parts, (x, y, wide));
        }
        let beside = group.parts.iter().any(spoken);
        let mut slim = true;
        let cells: Vec<((Laid, Option<Lit>), f32)> = group
            .parts
            .iter()
            .zip(wides.clone())
            .enumerate()
            .map(|(n, (part, own))| {
                let cell = self.cell(part, own);
                slim &= self.slim || cell.0.height == 0.0;
                let moved = match n {
                    _ if !beside || !self.slim => 0.0,
                    0 => -cell.0.start(),
                    n if n + 1 == count => own - cell.0.reach(),
                    _ => 0.0,
                };
                (cell, moved)
            })
            .collect();
        self.slim = slim;
        let tall = cells
            .iter()
            .map(|((laid, _), _)| laid.height)
            .fold(0.0, f32::max);
        let texts = cells
            .iter()
            .filter(|((laid, _), _)| laid.texts().next().is_some())
            .count();
        let lefts = wides.clone().scan(x, |left, own| {
            let at = *left;
            *left += own + gap;
            Some(at)
        });
        let frames = lefts.zip(wides);
        cells
            .into_iter()
            .zip(frames)
            .filter(|(((laid, _), _), _)| laid.height > 0.0)
            .for_each(|((cell, moved), (left, own))| {
                let rest = tall - cell.0.height;
                let down = match group.place {
                    None if texts > 1 => 0.0,
                    None | Some(Place::Middle) => rest / 2.0,
                    Some(Place::Start) => 0.0,
                    Some(Place::End) => rest,
                };
                self.framed(cell, (left + moved, y, own, tall), down);
            });
        y + tall
    }

    /// Whether `blocks` are what a job in the bubble asks: servers once set
    /// that under its control, which tells it by itself.
    fn asked(&self, blocks: &[Block]) -> bool {
        let said = blocks.first().and_then(quoted);
        self.applet
            .controls()
            .into_iter()
            .flat_map(jobs)
            .any(|(_, job)| said == Some(&*job.words))
    }

    /// Sets `parts` side by side: controls as wide as they are, and words
    /// and all else in the room they leave, in columns alike. Controls alone
    /// go on as many lines as they take, unless several tell what they
    /// change, each in a column of its own.
    fn row(&mut self, parts: &[Part], (x, y, wide): Room) -> f32 {
        let em = self.em;
        let gap = ASIDE * em;
        let owns: Vec<Option<f32>> = parts
            .iter()
            .map(|part| match self.shows(part) {
                true => self.own(part, wide),
                false => Some(-gap),
            })
            .collect();
        let fills = owns
            .iter()
            .filter(|own| own.is_none())
            .count();
        let first = self.count;
        let small: Vec<(u16, &Control)> = parts
            .iter()
            .scan(first, |next, part| {
                let number = *next;
                *next += part.controls().len() as u16;
                Some((number, part))
            })
            .zip(&owns)
            .filter_map(|((number, part), own)| match (part, own) {
                (Part::Control(control), Some(_)) => Some((number, control)),
                _ => None,
            })
            .collect();
        let telling = small
            .iter()
            .filter(|control| !self.untold(**control).is_empty())
            .count();
        let foot = if fills == 0 && telling < 2 {
            let between = -BETWEEN * em;
            let wides = owns
                .iter()
                .flatten()
                .map(|own| if *own < 0.0 { between } else { *own });
            let sizes = (BUTTON * em, BETWEEN * em);
            let (frames, end) = beside(wides, sizes, (x, y, wide));
            parts.iter().zip(frames).for_each(
                |(part, (left, top, own, tall))| {
                    let (laid, foot) = self.set(part, (left, top, own));
                    self.laid
                        .add(laid, (0.0, (tall - (foot - top)) / 2.0));
                },
            );
            end
        } else {
            let count = parts.len().max(1) as f32;
            let rest = wide - gap * (count - 1.0);
            let taken: f32 = owns.iter().flatten().sum();
            let each = match fills {
                0 => rest / count,
                fills => (rest - taken) / fills as f32,
            };
            if fills > 0 && each < ROOM * em {
                return self.stack(parts, (x, y, wide));
            }
            if fills == 0 {
                return self.columns(parts, (x, y, wide), each);
            }
            let wides: Vec<f32> = owns
                .iter()
                .map(|own| own.unwrap_or(each))
                .collect();
            self.line(parts, &wides, (x, y))
        };
        small
            .into_iter()
            .fold(foot, |foot, control| {
                self.under(control, (x, foot, wide))
            })
    }

    /// Sets `parts` in columns `each` wide: the foot of the tallest.
    fn columns(&mut self, parts: &[Part], (x, y, _): Room, each: f32) -> f32 {
        let step = each + ASIDE * self.em;
        (0..)
            .zip(parts)
            .map(|(n, part)| self.part(part, (x + n as f32 * step, y, each)))
            .fold(y, f32::max)
    }

    /// Sets `parts` as wide as `wides` says from `x` on, at one another's
    /// middle if they are not tall: the foot of the tallest.
    fn line(
        &mut self,
        parts: &[Part],
        wides: &[f32],
        (x, y): (f32, f32),
    ) -> f32 {
        let gap = ASIDE * self.em;
        let lefts = wides.iter().scan(x, |left, own| {
            let at = *left;
            *left += own + gap;
            Some(at)
        });
        let set: Vec<(Laid, f32)> = parts
            .iter()
            .zip(wides)
            .zip(lefts)
            .map(|((part, own), left)| self.set(part, (left, y, *own)))
            .collect();
        let foot = set
            .iter()
            .map(|(_, foot)| *foot)
            .fold(y, f32::max);
        let middle = foot - y <= TALL * self.em;
        set.into_iter()
            .for_each(|(laid, own)| {
                let down = if middle { (foot - own) / 2.0 } else { 0.0 };
                self.laid.add(laid, (0.0, down));
            });
        foot
    }

    /// How wide `part` is by itself, in a row `wide` pixels wide, if it is a
    /// control that needs no more, and not one to fill what room there is.
    fn own(&self, part: &Part, wide: f32) -> Option<f32> {
        let em = self.em;
        let Part::Control(control) = part else {
            return None;
        };
        if !control.label.is_empty() {
            return None;
        }
        match control.look {
            Shown::Button => Some(self.width(control)),
            Shown::Switch => Some(SWITCH.0 * em),
            Shown::Check => Some(BOX * em),
            Shown::Choice => Some(self.across(control)),
            Shown::Slider => None,
        }
        .filter(|own| *own <= wide)
    }

    /// How wide `control`, a button, is, whatever it reads.
    fn width(&self, control: &Control) -> f32 {
        let em = self.em;
        control
            .states
            .iter()
            .map(|state| span(&state.label, Type::new(em, STRONG)))
            .fold(0.0, f32::max)
            + PAD * em
    }

    /// How wide each option of `control` is.
    fn options(&self, control: &Control) -> Vec<f32> {
        let chosen = control.chosen(&|value| self.now(value));
        control
            .states
            .iter()
            .enumerate()
            .map(|(n, state)| {
                let kind = Lit::is(chosen == Some(n)).kind(self.em);
                span(&state.label, kind) + ROUND * self.em
            })
            .collect()
    }

    /// How wide the options of `control` are side by side.
    fn across(&self, control: &Control) -> f32 {
        let wides = self.options(control);
        let gaps = wides.len().saturating_sub(1) as f32;
        wides.iter().sum::<f32>() + gaps * BETWEEN * self.em
    }

    /// Sets `part` in `room`, by itself: what that lays out, and its foot. A
    /// button fills the room, and what a control changes is left out.
    fn set(&mut self, part: &Part, room: Room) -> (Laid, f32) {
        let before = mem::take(&mut self.laid);
        let (x, y, wide) = room;
        let foot = match part {
            Part::Control(control) if self.own(part, wide).is_some() => {
                match control.look {
                    Shown::Button => {
                        let face = self.face(control);
                        let number = self.number();
                        let tall = BUTTON * self.em;
                        self.button(&face, number, (x, y, wide, tall));
                        y + tall
                    },
                    _ => self.control(control, room),
                }
            },
            _ => self.part(part, room),
        };
        (mem::replace(&mut self.laid, before), foot)
    }

    /// The number of the control being set.
    fn number(&mut self) -> u16 {
        self.count += 1;
        self.count - 1
    }

    /// Sets `control`: its foot.
    fn control(&mut self, control: &Control, room: Room) -> f32 {
        let number = self.number();
        match control.look {
            Shown::Switch | Shown::Check => self.toggle(control, number, room),
            Shown::Choice => self.choice(control, number, room),
            Shown::Slider => self.slider(control, number, room),
            Shown::Button if control.label.is_empty() => {
                let (x, y, _) = room;
                let face = self.face(control);
                let foot = self.done(control, &face, room);
                let own = self.width(control).min(room.2);
                let tall = BUTTON * self.em;
                self.button(&face, number, (x, y, own, tall));
                foot.max(y + tall)
            },
            Shown::Button => self.head(control, number, room),
        }
    }

    /// Sets `control`, a button, at the end of the line that says what it is
    /// for, both at one middle: its foot.
    fn head(
        &mut self,
        control: &Control,
        number: u16,
        (x, y, wide): Room,
    ) -> f32 {
        let em = self.em;
        let own = self.width(control).min(wide / 2.0);
        let room = wide - own - ASIDE * em;
        let hand = self.title(true);
        let lines = wrap(&control.label, hand.0, room as i32, LINES);
        let words = lines.len() as f32 * TITLE * LINE * em;
        let tall = words.max(BUTTON * em);
        let from = (x, y + (tall - words) / 2.0, room);
        self.laid
            .say(&control.label, (hand, LINES), from);
        let face = self.face(control);
        let top = y + (tall - BUTTON * em) / 2.0;
        self.button(
            &face,
            number,
            (x + wide - own, top, own, BUTTON * em),
        );
        y + tall
    }

    /// What `control` changes that it does not show already.
    fn changes(&self, control: &Control) -> Vec<Told> {
        let mut told = control.told(&|value| self.now(value));
        if self.drawable(control, &told) {
            return Vec::new();
        }
        told.retain(|told| !echoed(control, told));
        told
    }

    /// What `control`, of this number, changes that no part shows.
    fn untold(&self, (number, control): (u16, &Control)) -> Vec<Told> {
        let mut told = self.changes(control);
        told.retain(|told| {
            let shown = |at| self.shown.contains(at);
            number != 0 || !told.at.iter().all(shown)
        });
        told
    }

    /// Shows what `control`, of this number, changes, if no other part does,
    /// under it, `y` being its foot, as the tablet arranges it: the new foot.
    fn under(
        &mut self,
        (number, control): (u16, &Control),
        (x, y, wide): Room,
    ) -> f32 {
        let told = self.untold((number, control));
        if told.is_empty() {
            return y;
        }
        let parts = self.exhibit(wide).arranged(&told);
        let about = mem::replace(&mut self.about, usize::from(number));
        let laid = self.apart(|setter| setter.stack(&parts, (0.0, 0.0, wide)));
        self.about = about;
        let drawn = laid.boxed(0.0)
            || laid
                .texts()
                .any(|(_, _, (_, top))| top < 1.0);
        let gap = if drawn { CLEAR } else { UNDER };
        let top = y + gap * self.em;
        let foot = top + laid.height;
        self.laid.add(laid, (x, top));
        foot
    }

    /// Whether the options of `control`, which changes what `told` say, are
    /// drawn, each as what it makes.
    fn drawable(&self, control: &Control, told: &[Told]) -> bool {
        let count = control.states.len();
        let ([told], Shown::Choice) = (told, control.look) else {
            return false;
        };
        let room = (Lit::Is, PLENTY, self.kit());
        let shown = |at| self.shown.contains(at);
        (2..=TILES).contains(&count)
            && !told.at.iter().any(shown)
            && told.now.is_some()
            && (0..count).all(|n| object(told, n, room).is_some())
    }

    /// What `control`, a button, reads, and the state a tap goes on to, if
    /// one does, and whether that is not the one it began with.
    fn face(&self, control: &Control) -> Face {
        let now = |value: &Value| self.now(value);
        let next = control.next(&now);
        let to = next.unwrap_or(
            control
                .states
                .len()
                .saturating_sub(1),
        );
        let label = control
            .states
            .get(to)
            .map(|state| state.label.clone())
            .unwrap_or_default();
        let goes = next.filter(|next| control.chosen(&now) != Some(*next));
        (label, goes, goes.is_some_and(|to| to > 0))
    }

    /// Sets, beside where `control`, a button, stands in its room, what it
    /// did, if its `face` is to undo that: its foot.
    fn done(
        &mut self,
        control: &Control,
        (label, goes, _): &Face,
        (x, y, wide): Room,
    ) -> f32 {
        let em = self.em;
        let own = span(label, Type::new(em, REGULAR)) + (PAD + 0.8) * em;
        let did = control
            .states
            .last()
            .filter(|_| label == UNDO && own < wide)
            .map(|state| self.lines(&state.label, wide - own))
            .unwrap_or_default();
        let tall = did.len() as f32 * LINE * em;
        let top = y + ((BUTTON * em - tall) / 2.0).max(0.0);
        self.write(&did, (x + own, top, wide - own), goes.is_some());
        top + tall
    }

    /// Draws button `number`, which reads as its `face` says, in `frame`.
    fn button(
        &mut self,
        (label, goes, filled): &Face,
        number: u16,
        frame: Frame,
    ) {
        let (line, tone) = match (goes, filled) {
            (Some(_), true) => (LINE_STRONG, PAPER),
            (Some(_), false) => (LINE_STRONG, TEXT_PRIMARY),
            (None, _) => (LINE_DEFAULT, TEXT_DISABLED),
        };
        match filled {
            true => {
                let look = Look::fill(line, CORNER * self.em);
                self.laid.put(look, frame);
            },
            false => self.boxed(frame, line, STROKE_DEFAULT),
        }
        let kind = Type::new(self.em, if *filled { STRONG } else { REGULAR });
        self.laid.put(
            Look::label(label, kind, tone, Align::Center),
            frame,
        );
        self.spot(frame, number, *goes);
    }

    /// Sets `control`, a switch or a box to tick, with its words beside it.
    fn toggle(
        &mut self,
        control: &Control,
        number: u16,
        (x, y, wide): Room,
    ) -> f32 {
        let em = self.em;
        let now = |value: &Value| self.now(value);
        let (chosen, next) = (control.chosen(&now), control.next(&now));
        let on = chosen == Some(1);
        let line = match next {
            Some(_) => LINE_STRONG,
            None => LINE_DEFAULT,
        };
        let size = match control.look {
            Shown::Check => (BOX * em, BOX * em),
            _ => (SWITCH.0 * em, SWITCH.1 * em),
        };
        let beside = size.0 + 0.8 * em;
        let (left, words) = match control.look {
            Shown::Check => (x, x + beside),
            _ => (x + wide - size.0, x),
        };
        let lines = self.lines(&control.label, wide - beside);
        let tall = (lines.len() as f32 * LINE * em).max(size.1);
        let first = SWITCH.1 * em;
        let frame = (left, y + (first - size.1) / 2.0, size.0, size.1);
        match control.look {
            Shown::Check => self.tick(frame, (on, line)),
            _ => self.flip(frame, (on, line)),
        }
        let above = (first - LINE * em) / 2.0;
        self.write(
            &lines,
            (words, y + above, wide - beside),
            next.is_some(),
        );
        let foot = y + above + tall;
        let whole = (x, y, wide, foot - y);
        self.spot(
            whole,
            number,
            next.filter(|to| Some(*to) != chosen),
        );
        foot
    }

    /// Draws a box in `frame`, ticked if `on`.
    fn tick(&mut self, frame: Frame, (on, line): (bool, u8)) {
        let round = CORNER * self.em;
        match on {
            true => self
                .laid
                .put(Look::fill(line, round), frame),
            false => self.boxed(frame, line, STROKE_DEFAULT),
        }
        if on {
            let icon = Look::Icon {
                color: ICON_INVERSE,
                icon: Icon::Check,
            };
            self.laid
                .put(icon, inner(frame, 0.2 * self.em));
        }
    }

    /// Draws a switch in `frame`, on or not.
    fn flip(&mut self, frame: Frame, (on, line): (bool, u8)) {
        let (x, y, wide, tall) = frame;
        let look = match on {
            true => Look::fill(line, tall / 2.0),
            false => Look::ring(line, STROKE_DEFAULT, tall / 2.0),
        };
        self.laid.put(look, frame);
        let knob = tall - 0.5 * self.em;
        let gap = (tall - knob) / 2.0;
        let (left, color) = match on {
            true => (x + wide - gap - knob, PAPER),
            false => (x + gap, line),
        };
        self.laid
            .put(Look::Disc { color }, (left, y + gap, knob, knob));
    }

    /// Sets `control` as its options: drawn, if they can be; or as chips, at
    /// the end of the line with its words if there is room for both, or else
    /// under them, alike and as wide as all; or, of many words, as a list.
    fn choice(
        &mut self,
        control: &Control,
        number: u16,
        (x, y, wide): Room,
    ) -> f32 {
        let em = self.em;
        let now = |value: &Value| self.now(value);
        let (chosen, open) = (control.chosen(&now), control.open(&now));
        let told = control.told(&now);
        if self.drawable(control, &told) {
            return self.tiles((control, &told[0]), number, (x, y, wide));
        }
        let wides = self.options(control);
        let across = self.across(control);
        let count = wides.len().max(1) as f32;
        let each = (wide - (count - 1.0) * BETWEEN * em) / count;
        let most = wides
            .iter()
            .copied()
            .fold(0.0, f32::max);
        let title = self.title(open);
        let name = span(&control.label, title.0);
        let one =
            !control.label.is_empty() && name + ASIDE * em + across <= wide;
        if !one && most > each {
            return self.radio(control, number, (x, y, wide));
        }
        let (x, y, wides) = match one {
            true => {
                let line = (x, y, wide - across, CHIP * em);
                self.laid
                    .line(&control.label, title, line);
                (x + wide - across, y, wides)
            },
            false => {
                let top = self.heading(control, open, (x, y, wide));
                (x, top, vec![each; control.states.len()])
            },
        };
        let gaps = (CHIP * em, BETWEEN * em);
        let room = (x, y, wide + 1.0);
        let (frames, end) = beside(wides.into_iter(), gaps, room);
        let states = control.states.iter().enumerate();
        states
            .zip(frames)
            .for_each(|((n, state), frame)| {
                let is = chosen == Some(n);
                let (line, stroke) = match is {
                    true => (LINE_STRONG, STROKE_CHOSEN),
                    false => (LINE_DEFAULT, STROKE_DEFAULT),
                };
                let tone = if open { TEXT_PRIMARY } else { TEXT_DISABLED };
                self.boxed(frame, line, stroke);
                let kind = Lit::is(is).kind(em);
                let look = Look::label(&state.label, kind, tone, Align::Center);
                self.laid.put(look, frame);
                self.spot(frame, number, (open && !is).then_some(n));
            });
        end
    }

    /// Sets `control`, which changes what `told` says, as what each of its
    /// options makes, side by side, and what that is called under it, after a
    /// circle that a tap fills.
    fn tiles(
        &mut self,
        (control, told): (&Control, &Told),
        number: u16,
        (x, y, wide): Room,
    ) -> f32 {
        let em = self.em;
        let y = self.heading(control, true, (x, y, wide));
        let (count, kit) = (control.states.len(), self.kit());
        let gaps = count.saturating_sub(1) as f32 * APART * em;
        let each = (wide - gaps) / count.max(1) as f32;
        let things: Vec<Object> = (0..count)
            .filter_map(|n| {
                let lit = Lit::is(told.now == Some(n));
                object(told, n, (lit, each, kit))
            })
            .collect();
        let drawn = things
            .iter()
            .map(|object| object.laid.height)
            .fold(0.0, f32::max);
        let foot = y + drawn + UNDER * em;
        (0..)
            .zip(things)
            .for_each(|(n, object)| {
                let left = x + n as f32 * (each + APART * em);
                let to = (
                    left + (each - object.wide) / 2.0,
                    y + (drawn - object.laid.height) / 2.0,
                );
                self.laid.add(object.laid, to);
            });
        let tall = LINE * em;
        control
            .states
            .iter()
            .enumerate()
            .for_each(|(n, state)| {
                let is = told.now == Some(n);
                let lit = Lit::is(is);
                let left = x + n as f32 * (each + APART * em);
                let beside = (DOT + 0.5) * em;
                let own = span(&state.label, lit.kind(em)) + 2.0;
                let own = own.min(each - beside);
                let from = left + (each - beside - own) / 2.0;
                let top = foot + (tall - DOT * em) / 2.0;
                let dot = (from, top, DOT * em, DOT * em);
                self.laid
                    .put(lit.edge(DOT * em / 2.0), dot);
                if is {
                    let look = Look::Disc { color: LINE_STRONG };
                    self.laid
                        .put(look, inner(dot, 0.24 * em));
                }
                let hand = lit.hand(em, Align::Start);
                self.laid.line(
                    &state.label,
                    hand,
                    (from + beside, foot, own, tall),
                );
                let whole = (left, y, each, foot + tall - y);
                self.spot(whole, number, (!is).then_some(n));
            });
        foot + tall
    }

    /// Sets `control` as its options one below the other, each with a circle
    /// before it, under its words.
    fn radio(
        &mut self,
        control: &Control,
        number: u16,
        (x, y, wide): Room,
    ) -> f32 {
        let em = self.em;
        let now = |value: &Value| self.now(value);
        let (chosen, open) = (control.chosen(&now), control.open(&now));
        let y = self.heading(control, open, (x, y, wide));
        let line = if open { LINE_STRONG } else { LINE_DEFAULT };
        let (left, gap) = ((BOX + 0.8) * em, 0.6 * em);
        let states = control.states.iter().enumerate();
        let foot = states.fold(y, |top, (n, state)| {
            let is = chosen == Some(n);
            let lines = self.lines(&state.label, wide - left);
            let tall = (lines.len() as f32 * LINE * em).max(BOX * em);
            let first = (BOX - LINE).max(0.0) / 2.0 * em;
            let words = (x + left, top + first, wide - left);
            self.write(&lines, words, open);
            let round = (x, top, BOX * em, BOX * em);
            self.laid.put(
                Look::ring(line, STROKE_DEFAULT, BOX * em / 2.0),
                round,
            );
            if is {
                let dot = inner(round, 0.38 * em);
                self.laid
                    .put(Look::Disc { color: line }, dot);
            }
            let whole = (x, top - gap / 2.0, wide, tall + gap);
            self.spot(whole, number, (open && !is).then_some(n));
            top + tall + gap
        });
        foot - gap
    }

    /// Sets `control` as the stops of a track, the chosen one's words over
    /// its right end.
    fn slider(
        &mut self,
        control: &Control,
        number: u16,
        (x, y, wide): Room,
    ) -> f32 {
        let em = self.em;
        let now = |value: &Value| self.now(value);
        let (chosen, open) = (control.chosen(&now), control.open(&now));
        let label = chosen
            .and_then(|chosen| control.states.get(chosen))
            .map(|state| state.label.clone())
            .unwrap_or_default();
        let strong = Type::new(em, STRONG);
        let tone = if open { TEXT_PRIMARY } else { TEXT_DISABLED };
        let head = (x, y, wide, LINE * em);
        self.laid.put(
            Look::label(&label, strong, tone, Align::End),
            head,
        );
        let least = (wide - span(&label, strong) - em).max(0.0);
        let title = self.title(open);
        self.laid
            .line(&control.label, title, (x, y, least, LINE * em));
        let y = y + LINE * em;
        let (knob, tall, thick) = (KNOB * em, TRACK * em, THICK * em);
        let mid = y + tall / 2.0;
        let gaps = control
            .states
            .len()
            .saturating_sub(1)
            .max(1) as f32;
        let step = (wide - knob) / gaps;
        let at = |n: usize| x + knob / 2.0 + n as f32 * step;
        let line = if open { LINE_STRONG } else { LINE_DEFAULT };
        let track = (at(0), mid - thick / 2.0, wide - knob, thick);
        self.laid
            .put(Look::fill(line, 0.0), track);
        (0..control.states.len()).for_each(|n| {
            let is = chosen == Some(n);
            let size = if is { knob } else { knob * 0.42 };
            let dot = (at(n) - size / 2.0, mid - size / 2.0, size, size);
            self.laid
                .put(Look::Disc { color: line }, dot);
            let reach = step.min(wide);
            let spot = (at(n) - reach / 2.0, y, reach, tall);
            self.spot(spot, number, (open && !is).then_some(n));
        });
        y + tall
    }

    /// Sets the words of `control` over what is chosen from: where that
    /// begins.
    fn heading(
        &mut self,
        control: &Control,
        open: bool,
        (x, y, wide): Room,
    ) -> f32 {
        if control.label.is_empty() {
            return y;
        }
        let title = (self.title(open), LINES);
        let foot = self
            .laid
            .say(&control.label, title, (x, y, wide));
        foot + CLEAR * self.em
    }

    /// `words`, what a control is called, broken into lines `wide` pixels
    /// wide.
    fn lines(&self, words: &str, wide: f32) -> Vec<String> {
        let kind = Type::new(self.em, STRONG);
        wrap(words, kind, wide as i32, LINES)
    }

    /// Writes `lines`, what a control is called, greyed unless it is `open`.
    fn write(&mut self, lines: &[String], (x, y, wide): Room, open: bool) {
        let kind = Type::new(self.em, STRONG);
        let tone = if open { TEXT_PRIMARY } else { TEXT_DISABLED };
        let tall = LINE * self.em;
        (0..)
            .zip(lines)
            .for_each(|(n, line)| {
                let frame = (x, y + n as f32 * tall, wide, tall);
                self.laid
                    .line(line, (kind, tone, Align::Start), frame);
            });
    }

    /// How what a control is called stands over what it changes or offers.
    fn title(&self, open: bool) -> (Type, u8, Align) {
        let tone = if open { TEXT_PRIMARY } else { TEXT_DISABLED };
        let kind = Type::new(TITLE * self.em, STRONG);
        (kind, tone, Align::Start)
    }

    /// Adds a box in `frame`, its outline in grey `color`, `stroke` thick.
    fn boxed(&mut self, frame: Frame, color: u8, stroke: f32) {
        let round = CORNER * self.em;
        self.laid
            .put(Look::ring(color, stroke, round), frame);
    }

    /// Has a tap in `frame` choose state `to` of control `number`, if there
    /// is one to choose.
    fn spot(&mut self, frame: Frame, number: u16, to: Option<usize>) {
        self.laid
            .spots
            .extend(to.map(|to| (frame, (number, to as u16))));
    }
}

/// Whether `control` shows all that `told` says already: its words are what
/// that is of, and its options are what each makes of it.
fn echoed(control: &Control, told: &Told) -> bool {
    let labels = control
        .states
        .iter()
        .map(|state| Some(&*state.label));
    control.look == Shown::Choice
        && told.docs.is_empty()
        && told.name == control.label
        && told
            .says
            .iter()
            .map(Option::as_deref)
            .eq(labels)
}

/// Whether `block` is no words, but stands in the middle by itself.
fn figure(block: &Block) -> bool {
    matches!(block, Block::Image(_) | Block::Math(_))
}

/// Whether `part` is but words.
fn spoken(part: &Part) -> bool {
    match part {
        Part::Each(states) => states.iter().flatten().all(spoken),
        Part::Group(group) => group.parts.iter().all(spoken),
        Part::While(_, parts) => parts.iter().all(spoken),
        Part::Text(blocks) => !blocks.iter().all(figure),
        Part::Control(_) | Part::Row(_) => false,
        Part::Shows(view) => view.words,
        Part::Caption(_) => true,
    }
}

/// Those of `told` that `view` is of: of what is said alike of several
/// documents, only the places it names.
fn narrowed(told: Vec<Told>, view: &View) -> Vec<Told> {
    told.into_iter()
        .filter_map(|told| {
            let has = |at: &u16| view.which.contains(at);
            if told.docs.is_empty() {
                return told
                    .at
                    .iter()
                    .any(has)
                    .then_some(told);
            }
            let (docs, at): (Vec<DocID>, Vec<u16>) = told
                .docs
                .iter()
                .zip(&told.at)
                .filter(|(_, at)| has(at))
                .unzip();
            (!docs.is_empty()).then_some(Told { docs, at, ..told })
        })
        .collect()
}

/// How far apart in ems a part is from the one `above` it: close if it says
/// more of that, and further if it tells of another thing.
fn apart(above: &Part, below: &Part) -> f32 {
    let drawn = |part: &Part| match part {
        Part::Shows(view) => !view.words,
        Part::Group(_) => true,
        _ => false,
    };
    match (above, below) {
        (Part::Control(control), Part::Caption(_))
            if control.look == Shown::Button =>
        {
            0.0
        },
        (_, Part::Caption(_)) => UNDER,
        (Part::Shows(view), below) if view.words && drawn(below) => CLEAR,
        (above, Part::Shows(view)) if view.words && drawn(above) => NEXT,
        (Part::Group(one), Part::Group(two)) if !one.boxed || !two.boxed => {
            NEXT
        },
        _ => GAP,
    }
}

/// The jobs `control` makes or changes, each with what it was.
fn jobs(control: &Control) -> Vec<(Option<&Routine>, &Routine)> {
    let [was, is] = &control.states[..] else {
        return Vec::new();
    };
    was.says
        .iter()
        .zip(&is.says)
        .filter_map(|pair| match pair {
            (
                Value::Config(Piece::Routine(_, was)),
                Value::Config(Piece::Routine(_, Some(is))),
            ) => Some((was.as_ref(), is)),
            _ => None,
        })
        .collect()
}

/// The words `block` quotes, if that is all it holds.
fn quoted(block: &Block) -> Option<&str> {
    let Block::Quote(within) = block else {
        return None;
    };
    let [Block::Para(runs)] = &within[..] else {
        return None;
    };
    let [Inline::Text(words)] = &runs[..] else {
        return None;
    };
    Some(words)
}

#[cfg(test)]
pub(super) mod test {
    use super::*;

    use stepanova_core::applet::State;
    use stepanova_core::entry::Fact;
    use stepanova_core::hash::DeviceID;
    use stepanova_core::meta::Root;
    use stepanova_core::profile::Docked;
    use stepanova_core::profile::Size;
    use stepanova_core::routine::DAILY;
    use stepanova_core::shelves::PAGES;
    use stepanova_core::shelves::Page;
    use stepanova_core::shelves::Section;
    use stepanova_core::shelves::Shelves;
    use stepanova_core::shelves::Split;

    use crate::canvas::laid::Item;
    use crate::ui::flow::Mark;

    const WIDE: f32 = 800.0;
    const EM: f32 = 30.0;

    pub(in crate::canvas) fn doc(n: u8) -> DocID {
        DocID::new([n; 16])
    }

    pub(in crate::canvas) fn tag(n: u8, has: bool) -> Value {
        Value::Entry(doc(n), Fact::Tag("Rivers".into(), has))
    }

    pub(in crate::canvas) fn sized(size: Size) -> Value {
        Value::Config(Piece::Answers(size))
    }

    /// A control called "Control", its states called by their numbers.
    pub(in crate::canvas) fn control(
        look: Shown,
        states: Vec<Vec<Value>>,
    ) -> Control {
        Control {
            label: "Control".into(),
            states: (0..)
                .zip(states)
                .map(|(n, says): (u32, _)| State {
                    label: n.to_string(),
                    says,
                })
                .collect(),
            look,
        }
    }

    pub(in crate::canvas) fn words(text: &str) -> Part {
        Part::Text(vec![Block::Para(vec![Inline::Text(text.into())])])
    }

    fn holding(parts: Vec<Part>) -> Applet {
        Applet {
            own: vec![0, 0],
            parts,
        }
    }

    /// The things of two documents, On Rivers tagged so, and of the size of
    /// answers.
    fn things() -> Things {
        let titles = [(1, "On Rivers"), (2, "On Lakes")];
        Things {
            values: vec![tag(1, true), tag(2, false), sized(Size::Medium)],
            titles: titles
                .map(|(n, title)| (doc(n), title.to_owned()))
                .into(),
        }
    }

    fn laid(parts: Vec<Part>, things: &Things) -> Laid {
        lay(&holding(parts), things, (WIDE, EM))
    }

    /// The words of the labels in `laid`, joined, with the grey of each.
    fn read(laid: &Laid) -> Vec<(String, u8)> {
        laid.items
            .iter()
            .filter_map(|item| match item {
                Item::Look(Look::Label { text, color, .. }, _) => {
                    Some((text.to_string(), *color))
                },
                _ => None,
            })
            .collect()
    }

    fn joined(laid: &Laid) -> String {
        let words: Vec<String> = read(laid)
            .into_iter()
            .map(|(text, _)| text)
            .collect();
        words.join(" ")
    }

    fn choices(laid: &Laid) -> Vec<Choice> {
        laid.spots
            .iter()
            .map(|(_, choice)| *choice)
            .collect()
    }

    #[test]
    fn a_control_of_what_was_changed_since_is_greyed_and_let_be() {
        let states = [Clock::Full, Clock::Half]
            .map(|clock| vec![Value::Config(Piece::Clock(clock))]);
        let sizes = [Size::Small, Size::Large].map(|is| vec![sized(is)]);
        let gone = [
            control(Shown::Button, states.to_vec()),
            control(Shown::Switch, sizes.to_vec()),
            control(Shown::Choice, sizes.to_vec()),
            control(Shown::Slider, sizes.to_vec()),
            control(Shown::Check, sizes.to_vec()),
        ];
        gone.into_iter()
            .for_each(|control| {
                let look = control.look;
                let shown = laid(vec![Part::Control(control)], &things());
                assert!(shown.spots.is_empty(), "{look:?}: nothing to tap");
                let grey = read(&shown)
                    .iter()
                    .any(|(_, color)| *color == TEXT_DISABLED);
                assert!(grey, "{look:?}");
            });
    }

    #[test]
    fn a_choice_offers_every_state_but_the_one_that_is_so() {
        let sizes = [Size::Small, Size::Medium, Size::Large];
        let states = sizes.map(|is| vec![sized(is)]);
        [Shown::Choice, Shown::Slider]
            .into_iter()
            .for_each(|look| {
                let control = control(look, states.to_vec());
                let shown = laid(vec![Part::Control(control)], &things());
                assert_eq!(choices(&shown), [(0, 0), (0, 2)], "{look:?}");
                let apart = shown.spots[0].0.0 < shown.spots[1].0.0;
                assert!(apart, "{look:?}: in their order");
            });
    }

    #[test]
    fn parts_not_shown_take_no_room_and_keep_the_numbers_of_the_rest() {
        let own = |at, is| vec![Value::Own(at, is)];
        let first = || {
            let states = vec![own(0, 0), own(0, 1)];
            Part::Control(control(Shown::Switch, states))
        };
        let second = || {
            let states = vec![own(1, 0), own(1, 1)];
            Part::Control(control(Shown::Switch, states))
        };
        let hidden = Part::While(own(0, 1), vec![words("Hint."), first()]);
        let parts = vec![first(), hidden, second()];
        let shut = laid(parts.clone(), &Things::default());
        assert_eq!(
            choices(&shut),
            [(0, 1), (2, 1)],
            "as they are written"
        );
        let plain = laid(vec![first(), second()], &Things::default());
        assert_eq!(shut.height, plain.height, "no gap in its place");
        let open = Applet {
            own: vec![1, 0],
            parts,
        };
        let open = lay(&open, &Things::default(), (WIDE, EM));
        assert_eq!(choices(&open), [(0, 0), (1, 0), (2, 1)]);
        let said: Vec<&str> = open
            .texts()
            .map(|(_, text, _)| text)
            .collect();
        assert_eq!(said, ["Hint.\n"]);
        assert!(open.height > shut.height);
    }

    #[test]
    fn small_buttons_wrap_and_other_parts_share_the_width() {
        let button = |n: usize| {
            let states = vec![vec![Value::Own(0, 0)], vec![Value::Own(0, 1)]];
            let mut button = control(Shown::Button, states);
            button.states[1].label = format!("Go on with case {n}");
            Part::Control(button)
        };
        let row = Part::Row((0..5).map(button).collect());
        let shown = laid(vec![row], &Things::default());
        let frames: Vec<Frame> = shown
            .spots
            .iter()
            .map(|(frame, _)| *frame)
            .collect();
        assert_eq!(frames.len(), 5);
        assert!(frames[4].1 > frames[0].1, "on more than one line");
        frames
            .iter()
            .for_each(|(x, _, wide, _)| {
                assert!(*x >= 0.0 && x + wide <= WIDE, "within");
            });
        let columns = Part::Row(vec![words("One."), words("Two.")]);
        let shown = laid(vec![columns], &Things::default());
        let places: Vec<(f32, f32)> = shown
            .texts()
            .map(|(.., at)| at)
            .collect();
        assert_eq!(places[0], (0.0, 0.0));
        assert_eq!(places[1].1, 0.0, "beside the first");
        assert!(places[1].0 > WIDE / 2.0, "{places:?}");
    }

    fn job(words: &str) -> Value {
        let job = Routine {
            on: Some(DeviceID::new([4; 16])),
            params: Params::default(),
            title: "Rivers".into(),
            words: words.into(),
            times: vec![420],
            session: doc(1),
            days: DAILY,
            id: 1,
        };
        Value::Config(Piece::Routine(1, Some(job)))
    }

    /// Where the label that begins with `words` is, and its grey.
    fn place(laid: &Laid, words: &str) -> (Frame, u8) {
        laid.items
            .iter()
            .find_map(|item| match item {
                Item::Look(Look::Label { text, color, .. }, frame) => text
                    .starts_with(words)
                    .then_some((*frame, *color)),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no {words}"))
    }

    /// The outlines in `laid` that are `least` ems wide or more, each with
    /// whether it stands out.
    fn boxes(laid: &Laid, least: f32) -> Vec<(Frame, bool)> {
        laid.items
            .iter()
            .filter_map(|item| match item {
                Item::Look(Look::Ring { color, .. }, frame) => {
                    Some((*frame, *color == LINE_STRONG))
                },
                Item::Look(Look::Dashes { .. }, frame) => Some((*frame, false)),
                _ => None,
            })
            .filter(|(frame, _)| frame.2 >= least * EM)
            .collect()
    }

    /// A button "Do" that takes the first of `states` to the second.
    fn button([was, is]: [Vec<Value>; 2]) -> Part {
        let mut button = control(Shown::Button, vec![was, is]);
        button.states[0].label = UNDO.into();
        button.states[1].label = "Do".into();
        Part::Control(button)
    }

    fn large() -> Part {
        button([Size::Medium, Size::Large].map(|is| vec![sized(is)]))
    }

    fn view(which: &[u16], sight: Sight, words: bool) -> Part {
        Part::Shows(View {
            which: which.into(),
            words,
            sight,
        })
    }

    fn row(parts: Vec<Part>) -> Group {
        Group {
            across: true,
            parts,
            ..Group::default()
        }
    }

    /// Parts of state `n`, in a box.
    fn side(n: u16, parts: Vec<Part>) -> Part {
        Part::Group(Group {
            boxed: true,
            of: Some(n),
            parts,
            ..Group::default()
        })
    }

    /// `parts` laid out, `values` being so.
    fn being(parts: Vec<Part>, values: Vec<Value>) -> Laid {
        let titles = things().titles;
        laid(parts, &Things { titles, values })
    }

    #[test]
    fn a_button_is_filled_while_it_offers_and_outlined_once_it_takes_back() {
        let shown = |now: Size| being(vec![large()], vec![sized(now)]);
        let filled = |shown: &Laid| {
            shown
                .items
                .iter()
                .any(|item| matches!(item, Item::Look(Look::Fill { .. }, _)))
        };
        let (before, after) = (shown(Size::Medium), shown(Size::Large));
        assert!(filled(&before) && !filled(&after));
        assert_eq!(place(&before, "Do").1, PAPER);
        assert_eq!(place(&after, UNDO).1, TEXT_PRIMARY);
        assert_eq!(choices(&before), [(0, 1)]);
        assert_eq!(choices(&after), [(0, 0)]);
        assert_eq!(
            before.spots[0].0, after.spots[0].0,
            "in one place"
        );
        let since = shown(Size::Small);
        assert!(!filled(&since) && since.spots.is_empty());
        let (name, _) = place(&before, "Control");
        let (x, y, wide, tall) = before.spots[0].0;
        assert_eq!(name.0, 0.0);
        assert!((x + wide - WIDE).abs() < 0.1, "at the other end");
        let middle = name.1 + name.3 / 2.0;
        assert!(
            (middle - y - tall / 2.0).abs() < 0.1,
            "in one line"
        );
    }

    #[test]
    fn a_change_shows_as_the_thing_both_ways_what_is_so_standing_out() {
        let shown = |now: Size| being(vec![large()], vec![sized(now)]);
        let halves = |shown: &Laid| {
            let halves = boxes(shown, 10.0);
            let [(one, is), (two, would)] = halves[..] else {
                panic!("two halves: {halves:?}");
            };
            assert!(
                (one.0 + two.0 + two.2 - WIDE).abs() < 1.0,
                "centred"
            );
            assert_eq!((one.1, one.2, one.3), (two.1, two.2, two.3));
            [is, would]
        };
        let (before, after) = (shown(Size::Medium), shown(Size::Large));
        assert_eq!(halves(&before), [true, false]);
        assert_eq!(halves(&after), [false, true]);
        assert_eq!(before.height, after.height, "nothing moves");
        assert!(joined(&before).contains("Answers are set in medium text."));
        assert!(joined(&after).contains("Answers are set in large text."));
        assert!(!joined(&before).contains('→'));
        let since = joined(&shown(Size::Small));
        assert!(
            since.contains("small text. Changed since."),
            "{since}"
        );
    }

    #[test]
    fn a_new_thing_is_dashed_until_it_is_there() {
        let none = Value::Config(Piece::Routine(1, None));
        let states = [&none, &job("News?")].map(|value| vec![value.clone()]);
        let shown =
            |n: usize| being(vec![button(states.clone())], states[n].clone());
        let dashed = |shown: &Laid| {
            shown
                .items
                .iter()
                .filter(|item| {
                    matches!(item, Item::Look(Look::Dashes { .. }, _))
                })
                .count()
        };
        let (before, after) = (shown(0), shown(1));
        assert_eq!(
            (dashed(&before), dashed(&after)),
            (7, 0),
            "seven days"
        );
        assert_eq!(before.height, after.height, "nothing moves");
        [&before, &after]
            .into_iter()
            .for_each(|shown| {
                assert!(joined(shown).contains("07:00"));
                assert_eq!(shown.texts().count(), 1, "what it asks");
            });
        let tags = [false, true].map(|has| vec![tag(2, has)]);
        let shown =
            |n: usize| being(vec![button(tags.clone())], tags[n].clone());
        assert_eq!((dashed(&shown(0)), dashed(&shown(1))), (1, 0));
        let told = joined(&shown(0));
        assert!(told.ends_with("On Lakes Rivers"), "{told}");
    }

    #[test]
    fn where_things_stand_is_for_the_bubble_to_say() {
        let of = |n: u16| view(&[0], Sight::State(n), false);
        let own = |parts: Vec<Part>| {
            let parts = iter::once(large())
                .chain(parts)
                .collect();
            let shown = laid(parts, &things());
            let boxes = boxes(&shown, 5.0);
            let [(one, is), (two, would)] = boxes[..] else {
                panic!("two, and none of the tablet's own: {boxes:?}");
            };
            assert!(is && !would, "what is so stands out");
            (one, two)
        };
        let (one, two) = own(vec![of(0), of(1)]);
        assert!(two.1 >= one.1 + one.3 && one.0 == two.0, "down");
        let shared = Group {
            shares: vec![1, 3],
            ..row(vec![of(0), of(1)])
        };
        let (one, two) = own(vec![Part::Group(shared)]);
        assert!(
            (two.2 / one.2 - 3.0).abs() < 0.01,
            "as its shares say"
        );
        let (one, two) = own(vec![
            side(0, vec![words("A proof.")]),
            side(1, vec![words("An idea.")]),
            view(&[0], Sight::Now, true),
        ]);
        assert_eq!(
            (one.2, two.2),
            (WIDE, WIDE),
            "its own in their place"
        );
        let narrow = row(vec![of(0); 9]);
        let shown = laid(vec![large(), Part::Group(narrow)], &things());
        let tops: Vec<f32> = boxes(&shown, 5.0)
            .iter()
            .map(|(frame, _)| frame.1)
            .collect();
        assert!(
            tops.is_sorted() && tops[0] < tops[8],
            "no room abreast"
        );
    }

    #[test]
    fn a_row_has_its_cells_in_place_and_boxes_alike() {
        let hint = Part::Each(vec![Vec::new(), vec![words("Larger.")]]);
        let tall = side(0, vec![words(&"many words ".repeat(30))]);
        let cells = vec![tall, side(1, vec![words("Few.")]), hint];
        let shown = |now: Size| {
            let group = Part::Group(row(cells.clone()));
            let both = view(&[0], Sight::Both, true);
            being(vec![large(), group, both], vec![sized(now)])
        };
        let (before, after) = (shown(Size::Medium), shown(Size::Large));
        let frames = |shown: &Laid| {
            boxes(shown, 5.0)
                .into_iter()
                .map(|(frame, _)| frame)
                .collect::<Vec<Frame>>()
        };
        let [one, two] = frames(&before)[..] else {
            panic!("two boxes");
        };
        assert_eq!(
            (one.1, one.3),
            (two.1, two.3),
            "as tall as the other"
        );
        assert_eq!(frames(&after), [one, two], "none moves");
        let texts = |shown: &Laid| shown.texts().count();
        assert_eq!((texts(&before), texts(&after)), (2, 3));
        let (_, _, (x, _)) = after.texts().last().unwrap();
        assert!(x > two.0 + two.2, "in the third column");
        let tone = |shown: &Laid| {
            let flows: Vec<u8> = shown
                .texts()
                .filter_map(|(flow, ..)| match flow.marks.first()? {
                    Mark::Text { tone, .. } => Some(*tone),
                    _ => None,
                })
                .collect();
            [flows[0], flows[1]]
        };
        let [is, not] = [Lit::Is, Lit::Not].map(Lit::tone);
        assert_eq!(
            tone(&before),
            [is, not],
            "pale while it is not so"
        );
        assert_eq!(tone(&after), [not, is]);
    }

    #[test]
    fn what_a_tap_would_bring_shows_if_no_part_says_it() {
        let shown = |parts: Vec<Part>| {
            let parts = iter::once(large())
                .chain(parts)
                .collect();
            boxes(&laid(parts, &things()), 10.0).len()
        };
        assert_eq!(shown(Vec::new()), 2);
        let before = view(&[0], Sight::State(0), false);
        assert_eq!(shown(vec![before.clone()]), 3, "only what was");
        let after = view(&[0], Sight::State(1), false);
        assert_eq!(shown(vec![after.clone()]), 1);
        assert_eq!(shown(vec![before, after.clone()]), 2);
        assert_eq!(shown(vec![view(&[0], Sight::Now, false)]), 1);
        assert_eq!(shown(vec![view(&[0], Sight::Usual, false)]), 2);
        assert_eq!(
            shown(vec![view(&[0], Sight::Both, true)]),
            0,
            "in words"
        );
        assert_eq!(
            shown(vec![view(&[9], Sight::Now, false)]),
            2,
            "nothing"
        );
        let hidden = Part::Each(vec![Vec::new(), vec![after]]);
        assert_eq!(shown(vec![hidden]), 2, "not there before the tap");
    }

    #[test]
    fn captions_stand_with_what_they_are_of() {
        let clocks = [Clock::Full, Clock::Half]
            .map(|clock| vec![Value::Config(Piece::Clock(clock))]);
        let shown = |place: Option<Place>| {
            let group = Group {
                parts: vec![
                    Part::Caption("Over".into()),
                    view(&[0], Sight::Now, false),
                    Part::Caption("Under".into()),
                ],
                place,
                ..Group::default()
            };
            let parts = vec![button(clocks.clone()), Part::Group(group)];
            let shown = being(parts, clocks[0].clone());
            let align = |words: &str| {
                shown
                    .items
                    .iter()
                    .find_map(|item| match item {
                        Item::Look(Look::Label { text, align, .. }, _) => {
                            (**text == *words).then_some(*align)
                        },
                        _ => None,
                    })
                    .unwrap()
            };
            let (face, _) = boxes(&shown, 10.0)[0];
            (align("Over"), align("Under"), face.0)
        };
        let (over, under, left) = shown(None);
        assert_eq!((over, under), (Align::Center, Align::Center));
        assert!(left > WIDE / 5.0, "both over the middle");
        let (over, under, left) = shown(Some(Place::Start));
        assert_eq!((over, under), (Align::Start, Align::Start));
        assert_eq!(left, 0.0);
    }

    #[test]
    fn options_are_drawn_as_what_they_make_unless_a_part_shows_that() {
        let sizes = [Size::Small, Size::Medium, Size::Large];
        let states = sizes.map(|is| vec![sized(is)]);
        let choice = || Part::Control(control(Shown::Choice, states.to_vec()));
        let tiles = laid(vec![choice()], &things());
        let drawn = boxes(&tiles, 5.0);
        let is: Vec<bool> = drawn
            .iter()
            .map(|(_, is)| *is)
            .collect();
        assert_eq!(is, [false, true, false], "as they are listed");
        tiles
            .spots
            .iter()
            .zip([drawn[0].0, drawn[2].0])
            .for_each(|((spot, _), tile)| {
                assert!(spot.0 <= tile.0 && spot.1 <= tile.1, "all of it");
                assert!(spot.1 + spot.3 > tile.1 + tile.3, "and its name");
            });
        let own = view(&[0], Sight::Now, false);
        let chips = laid(vec![choice(), own], &things());
        assert_eq!(boxes(&chips, 10.0).len(), 1, "that part");
        assert!(chips.spots[0].0.3 < 3.0 * EM, "a line of options");
    }

    #[test]
    fn a_document_shows_as_the_library_would_have_it() {
        let facts = |title: &str, authors: &[&str], has: bool| {
            let authors = authors
                .iter()
                .map(|name| (*name).into());
            vec![
                Value::Entry(doc(1), Fact::Title(title.into())),
                Value::Entry(doc(1), Fact::Authors(authors.collect())),
                tag(2, has),
            ]
        };
        let states = [
            facts("rivers_final", &[], false),
            facts("On Rivers", &["Ann Writer"], true),
        ];
        let shown = being(vec![button(states.clone())], states[0].clone());
        let told = joined(&shown);
        let (_, old) = place(&shown, "rivers_final");
        let (_, new) = place(&shown, "Ann Writer");
        assert_eq!([old, new], [Lit::Is, Lit::Not].map(Lit::tone));
        assert!(told.contains("No authors"), "{told}");
        assert!(
            told.contains("On Lakes Rivers"),
            "its tag: {told}"
        );
        assert_eq!(boxes(&shown, 10.0).len(), 2, "side by side");
    }

    #[test]
    fn of_many_documents_some_show_and_the_rest_are_counted() {
        let states = [false, true].map(|has| {
            (1..=11)
                .map(|n| tag(n, has))
                .collect::<Vec<Value>>()
        });
        let things = Things {
            titles: (1..=11)
                .map(|n| (doc(n), format!("Part {n}")))
                .collect(),
            values: states[0].clone(),
        };
        let told = joined(&laid(vec![button(states)], &things));
        assert_eq!(told.matches("Part").count(), 8, "{told}");
        assert!(told.ends_with("and 3 more"), "{told}");
    }

    #[test]
    fn of_what_a_job_asks_a_bubble_shows_three_lines_and_what_is_new() {
        let shown = |[was, is]: [Option<&str>; 2]| {
            let states = [was, is].map(|asks| {
                let none = Value::Config(Piece::Routine(1, None));
                vec![asks.map_or(none, job)]
            });
            let shown = being(vec![button(states.clone())], states[0].clone());
            shown
                .texts()
                .map(|(flow, plain, _)| {
                    (plain.trim_end().to_owned(), flow.height)
                })
                .collect::<Vec<(String, f32)>>()
        };
        let long = "What is new in the study of rivers? ".repeat(3_000);
        let (_, line) = shown([None, Some("?")])[0];
        let (words, tall) = &shown([None, Some(&long)])[0];
        assert_eq!((tall / line).round(), 3.0, "{words}");
        let head = words.trim_end_matches('…');
        assert!(
            head.len() < words.len() && head.len() > 60,
            "{words}"
        );
        assert!(long.starts_with(head), "{words}");
        let (one, _) = &shown([None, Some(&"a".repeat(3_000))])[0];
        assert!(one.contains('…') && one.len() < 1_000, "{one}");
        assert_eq!(
            shown([None, Some("News?\n\nNow.")])[0].0,
            "News? Now."
        );
        let other = format!("{long}And of lakes? {long}");
        let twice = format!("{long}{long}");
        let both = shown([Some(&twice), Some(&other)]);
        assert_eq!(both.len(), 2, "as it is and as it would be");
        assert!(both[1].0.starts_with("… "), "{}", both[1].0);
        assert!(
            both[1].0.contains("And of lakes?"),
            "{}",
            both[1].0
        );
    }

    #[test]
    fn a_job_is_told_by_the_tablet_s_clock_and_its_usual_model() {
        let told = |clock: Clock, tier: Tier| {
            let none = Value::Config(Piece::Routine(1, None));
            let button = button([vec![none.clone()], vec![job("News?")]]);
            let applet = holding(vec![button]);
            let all = Things {
                values: vec![
                    Value::Config(Piece::Effort(Effort::Medium)),
                    Value::Config(Piece::Clock(clock)),
                    Value::Config(Piece::Tier(tier)),
                    none,
                ],
                ..Things::default()
            };
            joined(&lay(&applet, &all.of(&applet), (WIDE, EM)))
        };
        let usual = told(Clock::Half, Tier::Balanced);
        assert!(usual.contains("7:00 AM"), "{usual}");
        assert!(!usual.contains("balanced"), "{usual}");
        let other = told(Clock::Full, Tier::Fast);
        assert!(
            other.contains("07:00 balanced · medium"),
            "{other}"
        );
    }

    fn section(title: &str, rows: bool) -> Shelves {
        Shelves::Section(Section {
            title: title.into(),
            rows,
            ..Section::default()
        })
    }

    #[test]
    fn pages_of_the_library_are_drawn_as_they_are_divided() {
        let split = |below: bool| {
            Shelves::Split(Box::new(Split {
                second: section("Lakes", true),
                first: section("Rivers", false),
                share: 250,
                below,
            }))
        };
        let shown = |pages: [Vec<Page>; 2]| {
            let states =
                pages.map(|pages| vec![Value::Config(Piece::Pages(pages))]);
            being(vec![button(states.clone())], states[0].clone())
        };
        let all = Page::Upright(section("All", false));
        let both = Page::Each(split(true), split(false));
        let added = shown([vec![all.clone()], vec![all.clone(), both.clone()]]);
        let told = joined(&added);
        assert!(!told.contains("All"), "only what is new: {told}");
        let large: Vec<Frame> = boxes(&added, 5.0)
            .into_iter()
            .map(|(frame, _)| frame)
            .collect();
        let [upright, aslant] = large[..] else {
            panic!("a page each way: {large:?}");
        };
        assert!(upright.2 < upright.3 && aslant.2 > aslant.3);
        let (lakes, _) = place(&added, "Lakes");
        let part = (lakes.1 - upright.1) / upright.3;
        assert!(
            (0.25..0.32).contains(&part),
            "a quarter down: {part}"
        );
        let turned = shown([vec![both], vec![Page::Upright(split(true))]]);
        assert_eq!(
            boxes(&turned, 5.0).len(),
            3,
            "those before, and after"
        );
        let many: Vec<Page> = (0..PAGES)
            .map(|n| Page::Upright(section(&format!("Page {n}"), true)))
            .collect();
        let many = shown([many, vec![all]]);
        inside(&many);
    }

    /// Holds that all of `laid` is within its room.
    fn inside(laid: &Laid) {
        laid.items
            .iter()
            .map(|item| match item {
                Item::Look(_, frame) => *frame,
                Item::Text(flow, _, (x, y)) => {
                    (*x, *y, flow.reach(), flow.height)
                },
            })
            .for_each(|frame| {
                let (x, y, wide, tall) = frame;
                assert!(x >= -1.0 && x + wide <= WIDE + 1.0, "{frame:?}");
                assert!(y >= -1.0 && y + tall <= laid.height + 1.0);
            });
    }

    #[test]
    fn panels_are_drawn_on_a_screen_where_they_are() {
        let panel = |items: &[u16], edge: u8| Docked {
            items: items.into(),
            place: None,
            edge,
        };
        let shown = |panels: Vec<Docked>| {
            let states = [None, Some(panels)].map(|panels| {
                vec![Value::Config(Piece::Layout(Root::Pdf, panels))]
            });
            let own = view(&[0], Sight::State(1), false);
            let parts = vec![button(states.clone()), own];
            being(parts, states[0].clone())
        };
        let icons = |shown: &Laid| {
            let icons = shown
                .items
                .iter()
                .filter_map(|item| match item {
                    Item::Look(Look::Icon { .. }, frame) => Some(*frame),
                    _ => None,
                });
            icons.collect::<Vec<Frame>>()
        };
        let one = shown(vec![panel(&[1, 14, 2], 0)]);
        let two = shown(vec![panel(&[1, 14, 2], 0), panel(&[8, 9], 1)]);
        assert_eq!((icons(&one).len(), icons(&two).len()), (2, 4));
        let (screen, _) = boxes(&two, 10.0)[0];
        let middle = screen.0 + screen.2 / 2.0;
        let sides: Vec<bool> = icons(&two)
            .iter()
            .map(|frame| frame.0 < middle)
            .collect();
        assert_eq!(sides, [true, true, false, false]);
        inside(&two);
    }

    #[test]
    fn whatever_is_put_in_whatever_all_of_it_has_room() {
        let sights = [
            Sight::State(0),
            Sight::State(1),
            Sight::State(7),
            Sight::Usual,
            Sight::Both,
            Sight::Now,
        ];
        let clocks = [Clock::Full, Clock::Half];
        let states = [0, 1].map(|n| {
            vec![
                Value::Config(Piece::Routine(1, None)),
                Value::Config(Piece::Clock(clocks[n])),
                Value::Config(Piece::Idle(20 * (n as u16 + 1))),
                Value::Entry(doc(1), Fact::Date(format!("190{n}"))),
                tag(2, n == 1),
                tag(1, n == 0),
            ]
        });
        let mut states = states;
        states[1][0] = job(&"What is new in rivers? ".repeat(40));
        let views = |sight: Sight| {
            [false, true]
                .into_iter()
                .flat_map(move |words| {
                    (0..6).map(move |at| view(&[at], sight, words))
                })
        };
        let leaves: Vec<Part> = sights
            .into_iter()
            .flat_map(views)
            .chain([words("Few words."), Part::Caption("Small".into())])
            .collect();
        let nest = |parts: &[Part], n: usize| {
            Part::Group(Group {
                place: [None, Some(Place::End), Some(Place::Middle)][n % 3],
                of: [None, Some(0), Some(1), Some(9)][n % 4],
                shares: vec![1, 20, 0][..n % 4 % 3].into(),
                parts: parts.into(),
                boxed: n % 5 < 2,
                across: n.is_multiple_of(2),
            })
        };
        let grown = (0..4).fold(leaves, |parts, deep| {
            parts
                .chunks(2 + deep % 2)
                .enumerate()
                .map(|(n, parts)| nest(parts, n + deep))
                .collect()
        });
        states
            .clone()
            .into_iter()
            .for_each(|now| {
                let parts = iter::once(button(states.clone()))
                    .chain(grown.clone())
                    .collect();
                inside(&being(parts, now));
            });
    }

    #[test]
    fn a_box_has_the_only_outline_around_a_sample() {
        let sample = |boxed: bool| {
            let group = Part::Group(Group {
                parts: vec![
                    view(&[0], Sight::State(1), false),
                    Part::Caption("Large".into()),
                ],
                boxed,
                ..Group::default()
            });
            laid(vec![large(), group], &things())
        };
        let (plain, boxed) = (sample(false), sample(true));
        assert_eq!(boxes(&plain, 10.0).len(), 1, "its own");
        assert_eq!(boxes(&boxed, 10.0).len(), 1, "that of the box");
        let (text, _) = place(&boxed, "Large");
        let (_, _, (left, _)) = boxed.texts().next().unwrap();
        assert_eq!(text.0, left, "in line with the sample");
    }

    #[test]
    fn what_is_said_under_a_drawing_stands_in_the_middle_with_it() {
        let turns = [None, Some(0)]
            .map(|turns| vec![Value::Config(Piece::Locked(turns))]);
        let below = |part: Part| {
            let swap = Part::Each(vec![vec![part], Vec::new()]);
            let drawing = view(&[0], Sight::Now, false);
            let parts = vec![button(turns.clone()), drawing, swap];
            being(parts, turns[0].clone())
        };
        let align = |shown: &Laid, words: &str| {
            shown
                .items
                .iter()
                .find_map(|item| match item {
                    Item::Look(Look::Label { text, align, .. }, _) => text
                        .starts_with(words)
                        .then_some(*align),
                    _ => None,
                })
        };
        let caption = below(Part::Caption("Either way up".into()));
        assert_eq!(align(&caption, "Either"), Some(Align::Center));
        let told = below(view(&[0], Sight::Now, true));
        assert_eq!(align(&told, "The screen"), Some(Align::Center));
        let text = below(words("Either way up."));
        let (flow, _, (left, _)) = text.texts().next().unwrap();
        let middle = left + flow.reach() / 2.0;
        assert!((middle - WIDE / 2.0).abs() < 1.0, "{middle}");
    }

    #[test]
    fn a_drawing_beside_words_stands_at_the_edge_of_the_row() {
        let turns = [None, Some(0)]
            .map(|turns| vec![Value::Config(Piece::Locked(turns))]);
        let drawing = || view(&[0], Sight::Now, false);
        let said = || words("It turns.");
        let ends = |parts: Vec<Part>| {
            let row = Part::Group(Group {
                across: true,
                parts,
                ..Group::default()
            });
            let parts = vec![button(turns.clone()), row];
            let shown = being(parts, turns[0].clone());
            let drawn = boxes(&shown, 0.0)
                .into_iter()
                .map(|(frame, _)| frame)
                .filter(|frame| frame.1 > 3.0 * EM);
            drawn.fold(
                (WIDE, 0.0_f32),
                |(left, right), (x, _, wide, _)| {
                    (left.min(x), right.max(x + wide))
                },
            )
        };
        let (left, _) = ends(vec![drawing(), said()]);
        assert!(left.abs() < 1.0, "at the left: {left}");
        let (_, right) = ends(vec![said(), drawing()]);
        assert!(
            (right - WIDE).abs() < 1.0,
            "at the right: {right}"
        );
        let (left, right) = ends(vec![said(), drawing(), said()]);
        assert!((left + right - WIDE).abs() < EM, "between them");
        let (left, _) = ends(vec![drawing(), drawing()]);
        assert!(left > EM / 2.0, "in its half: {left}");
    }

    #[test]
    fn a_caption_stands_under_the_middle_of_however_wide_a_drawing() {
        let states = [1, PAGES].map(|count| {
            let page = Page::Upright(section("All", false));
            vec![Value::Config(Piece::Pages(vec![page; count]))]
        });
        states.iter().for_each(|now| {
            let parts = vec![
                button(states.clone()),
                view(&[0], Sight::Now, false),
                Part::Caption("As it is".into()),
            ];
            let shown = being(parts, now.clone());
            let middle = shown
                .items
                .iter()
                .any(|item| match item {
                    Item::Look(Look::Label { text, align, .. }, _) => {
                        text == "As it is" && *align == Align::Center
                    },
                    _ => false,
                });
            assert!(middle, "{now:?}");
        });
    }

    #[test]
    fn several_things_each_have_a_name_and_start_at_the_left() {
        let panel = Docked {
            items: vec![1, 2],
            place: None,
            edge: 0,
        };
        let states = [None, Some(vec![panel])].map(|panels| {
            [Root::Pdf, Root::Epub]
                .map(|root| Value::Config(Piece::Layout(root, panels.clone())))
                .to_vec()
        });
        let shown = |parts: Vec<Part>| {
            let parts = iter::once(button(states.clone()))
                .chain(parts)
                .collect();
            being(parts, states[0].clone())
        };
        let both = shown(vec![view(&[0, 1], Sight::Now, false)]);
        let screens = |shown: &Laid| {
            let mut all = boxes(shown, 10.0);
            all.retain(|(frame, _)| frame.3 > 10.0 * EM);
            all
        };
        let own = shown(Vec::new());
        assert_eq!(screens(&own).len(), 4, "each both ways");
        let screens = screens(&both);
        assert_eq!(screens.len(), 2, "each once");
        assert_eq!(screens[0].0.1, screens[1].0.1, "side by side");
        ["PDF", "EPUB"]
            .into_iter()
            .zip(screens)
            .for_each(|(name, (screen, _))| {
                let (name, _) = place(&both, name);
                let middle = |frame: Frame| frame.0 + frame.2 / 2.0;
                assert!((middle(name) - middle(screen)).abs() < 1.0);
                assert!(name.1 >= screen.1 + screen.3, "under it");
            });
        let names = ["PDF", "EPUB"].map(|name| place(&own, name).0);
        assert_eq!([names[0].0, names[1].0], [0.0, 0.0]);
    }
}
