//! # Eye Module
//!
//! An interactive bubble as the tablet will show it, for the agent that made
//! it to look at before it leaves it: a picture of it as it stands and one
//! after each tap it can have, laid out and painted by the very code the
//! tablet draws it with, and what can be measured of them. How a bubble is
//! composed is the agent's to decide and to judge. What is said here is what
//! an eye may pass over in a picture, such as edges that nearly line up: it
//! tells where things are, and never moves any.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::sync::Arc;

use anyhow::Context;
use anyhow::Result;
use anyhow::bail;
use anyhow::ensure;
use stepanova_core::applet::Applet;
use stepanova_core::applet::Facet;
use stepanova_core::applet::Group;
use stepanova_core::applet::Look;
use stepanova_core::applet::Part;
use stepanova_core::applet::Sight;
use stepanova_core::applet::Value;
use stepanova_core::applet::View;
use stepanova_core::config::Piece;
use stepanova_core::hash::DeviceID;
use stepanova_core::hash::DocID;
use stepanova_core::hash::Hash;
use stepanova_core::profile::Size;
use stepanova_core::richtext::Block;
use stepanova_draw::drawing::Drawing;
use stepanova_ui::bubble::applet::BUTTON;
use stepanova_ui::bubble::applet::FOOT;
use stepanova_ui::bubble::applet::MANNERS;
use stepanova_ui::bubble::applet::PICKER;
use stepanova_ui::bubble::applet::TITLE;
use stepanova_ui::bubble::applet::Things;
use stepanova_ui::bubble::applet::lay;
use stepanova_ui::bubble::applet::subtitle;
use stepanova_ui::bubble::applet::tapped;
use stepanova_ui::bubble::card::INSET;
use stepanova_ui::bubble::card::ROOM;
use stepanova_ui::bubble::card::picture;
use stepanova_ui::bubble::laid::Frame;
use stepanova_ui::bubble::laid::Laid;
use stepanova_ui::bubble::laid::Piece as Placed;
use stepanova_ui::flow::em;
use tiny_skia::FilterQuality;
use tiny_skia::Pixmap;
use tiny_skia::PixmapPaint;
use tiny_skia::Transform;

use crate::Service;

/* CONSTANTS */

/// How many ways a tap may leave a bubble that are shown.
const TAPS: usize = 2;
/// How near two edges are, in ems, to be one, and to seem meant to be.
const ONE: f32 = 0.1;
const NEAR: f32 = 1.0;
/// How narrow and how long a column of words is that is tiring to read.
const NARROW: f32 = 14.0;
const LONG: f32 = 9.0;
/// How much room is left under a part of a row, in ems, to make it look hung
/// from what is above.
const HUNG: f32 = 2.0;
/// How much of the room under something, at least, is over it too, up to a
/// line, for it not to lean on that.
const LEAN: f32 = 0.7;
/// How much of the room goes unused at one side to look out of balance.
const BARE: f32 = 0.35;
/// How much of the room is free on both sides of what stands in the middle for
/// that to look lost under a title and a control at the edges, and how tall,
/// in ems, those are in one line at most.
const LOST: f32 = 0.25;
const ROW: f32 = 5.0;
/// How tall, in ems, a few words are at most.
const FEW: f32 = 4.0;
/// How many characters a label under a picture has at most to be read at a
/// glance.
const BRIEF: usize = 24;
/// How much of an upright screen a bubble may take, in pixels.
const SCREEN: f32 = 1_300.0;
/// The most of them it may take, and how tall a picture of it is at most: a
/// model takes no larger one among many.
const LONGEST: f32 = 7_000.0;
/// How narrow, in ems, what a view shows is too small to see.
const SLIGHT: f32 = 1.2;
const SEEN: f32 = 2_500.0;
/// How many ems a bubble may grow by a tap before that is told.
const GROWTH: f32 = 3.0;
/// How many parts a title takes that has something under it.
const TITLED: usize = 3;
/// How many pieces the places of are told.
const LISTED: usize = 24;

/* STRUCTURES */

/// A bubble as it would be shown.
pub(crate) struct Sheet {
    /// What has it be so.
    pub(crate) name: String,
    /// The same, as a picture.
    pub(crate) picture: Vec<u8>,
    laid: Laid,
    /// The size of its text, in pixels.
    em: f32,
}

/* IMPLEMENTATIONS */

impl Service {
    /// How the things are that `applet` is of and is told by, on tablet
    /// `device` and in the library.
    pub(crate) fn things(&self, applet: &Applet, device: DeviceID) -> Things {
        let sized = Value::Config(Piece::Answers(Size::Medium));
        let mut values: Vec<Value> = Vec::new();
        applet
            .values()
            .into_iter()
            .chain(&MANNERS)
            .chain([&sized])
            .for_each(|value| {
                if !values
                    .iter()
                    .any(|known| known.of(value))
                {
                    values.extend(self.now(value, Some(device)));
                }
            });
        let titled = |doc: DocID| {
            let (card, _) = self.tables().card(doc).ok()??;
            Some((doc, card.title))
        };
        let titles: BTreeMap<DocID, String> = values
            .iter()
            .filter_map(Value::doc)
            .filter_map(titled)
            .collect();
        Things { titles, values }
    }

    /// `applet` as it would be shown, things being as `things` say, and as a
    /// tap would leave it.
    pub(crate) fn sheets(
        &self,
        applet: &Applet,
        things: &Things,
    ) -> Result<Vec<Sheet>> {
        let now = |value: &Value| applet.now(value, &|value| things.now(value));
        let controls = applet.controls();
        let control = controls
            .first()
            .context("It has nothing to tap.")?;
        let chosen = control.chosen(&now);
        let picks = control.states.len() > 2;
        let taps = control
            .states
            .iter()
            .enumerate()
            .filter(|(to, _)| Some(*to) != chosen)
            .take(TAPS)
            .map(|(to, state)| {
                let name = match picks {
                    true => format!("Once \"{}\" is tapped", state.label),
                    false => "After the tap".into(),
                };
                let (applet, things) = tapped(applet, things, to);
                self.sheet(name, &applet, &things)
            });
        [self.sheet("As it stands".into(), applet, things)]
            .into_iter()
            .chain(taps)
            .collect()
    }

    /// `applet` as it is shown while things are as `things` say, called
    /// `name`.
    fn sheet(
        &self,
        name: String,
        applet: &Applet,
        things: &Things,
    ) -> Result<Sheet> {
        let sized = Value::Config(Piece::Answers(Size::Medium));
        let em = match things.now(&sized) {
            Some(Value::Config(Piece::Answers(size))) => em(size),
            _ => em(Size::Medium),
        };
        let laid = lay(applet, things, (ROOM, em));
        ensure!(
            laid.height < LONGEST,
            "It is too long for a bubble. Say in the answer what need not be \
             hidden, and the rest in fewer words."
        );
        let slight = laid
            .pieces
            .iter()
            .find(|((_, _, wide, tall), name)| {
                (name.starts_with("the view of")
                    || name.starts_with("the sentence on"))
                    && *tall > 0.0
                    && *wide < SLIGHT * em
            });
        if let Some((_, name)) = slight {
            bail!(
                "The user is to see what they agree to, and {name} is too \
                 narrow for that. Give it more of the width."
            );
        }
        let figure = |object: Hash| {
            let bytes = self.objects.read(&object).ok()?;
            Drawing::read(&bytes).map(Arc::new)
        };
        let (pixels, (wide, tall)) = picture(&laid, figure);
        let sheet = Pixmap::new(wide as u32, tall as u32);
        let mut sheet = sheet.context("It is too large to look at.")?;
        sheet
            .data_mut()
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(pixels)
            .for_each(|(to, pixel)| {
                let [blue, green, red, _] = pixel.to_le_bytes();
                to.copy_from_slice(&[red, green, blue, u8::MAX]);
            });
        Ok(Sheet {
            picture: shrunk(sheet)?.encode_png()?,
            laid,
            name,
            em,
        })
    }
}

impl Sheet {
    /// Its pieces, each with its room in ems.
    fn pieces(&self) -> Vec<Placed> {
        self.sized(&self.laid.pieces)
    }

    /// `pieces`, which are some of its own, in the same way.
    fn sized(&self, pieces: &[Placed]) -> Vec<Placed> {
        let em = self.em;
        pieces
            .iter()
            .map(|((x, y, wide, tall), name)| {
                (
                    (x / em, y / em, wide / em, tall / em),
                    name.clone(),
                )
            })
            .collect()
    }

    /// What an eye may pass over in it.
    fn notes(&self) -> Vec<String> {
        let pieces = self.pieces();
        [
            beyond(&pieces, ROOM / self.em),
            narrow(&pieces),
            edges(&pieces),
            apart(&pieces),
            ruled(&pieces),
            torn(&pieces, ROOM / self.em),
            leaning(
                &pieces,
                (self.laid.height / self.em, INSET as f32 / self.em),
            ),
            self.laid
                .rows
                .iter()
                .flat_map(|row| hung(&self.sized(row)))
                .collect(),
        ]
        .concat()
    }
}

/// `sheet`, made smaller if it is too tall to be shown to a model as it is.
fn shrunk(sheet: Pixmap) -> Result<Pixmap> {
    let scale = SEEN / sheet.height() as f32;
    if scale >= 1.0 {
        return Ok(sheet);
    }
    let wide = (sheet.width() as f32 * scale).ceil();
    let mut small = Pixmap::new(wide as u32, SEEN as u32)
        .context("It is too long to look at.")?;
    let paint = PixmapPaint {
        quality: FilterQuality::Bilinear,
        ..PixmapPaint::default()
    };
    let place = Transform::from_scale(scale, scale);
    small.draw_pixmap(0, 0, sheet.as_ref(), &paint, place, None);
    Ok(small)
}

/// What can be measured of `applet`, whose `sheets` those are: what to look
/// at again, and where all of it is.
pub(crate) fn measured(applet: &Applet, sheets: &[Sheet]) -> String {
    let mut notes = Vec::new();
    let leaning = sheets
        .iter()
        .take(1)
        .flat_map(|sheet| uneven(&sheet.pieces(), ROOM / sheet.em));
    sheets
        .iter()
        .flat_map(Sheet::notes)
        .chain(leaning)
        .chain(pick(applet))
        .chain(labels(applet))
        .chain(changes(sheets))
        .for_each(|note| {
            if !notes.contains(&note) {
                notes.push(note);
            }
        });
    let notes = match notes.is_empty() {
        true => "Nothing to remark on.".into(),
        false => format!("- {}", notes.join("\n- ")),
    };
    let first = sheets.first();
    let places: Vec<String> = first
        .into_iter()
        .flat_map(Sheet::pieces)
        .take(LISTED)
        .map(|((x, y, wide, tall), name)| {
            format!("- {name}: {x:.1}, {y:.1}; {wide:.1} by {tall:.1}")
        })
        .collect();
    let (wide, tall, around) = first.map_or((0.0, 0.0, 0.0), |sheet| {
        let em = sheet.em;
        (
            ROOM / em,
            sheet.laid.height / em,
            INSET as f32 / em,
        )
    });
    format!(
        "Measured, in ems:\n{notes}\nWhere things are as it stands, from the \
         left and the top, and how wide and tall, in a room {wide:.1} by \
         {tall:.1}, with {around:.1} free around it to the edge of the \
         bubble:\n{}",
        places.join("\n")
    )
}

/// Those of `pieces` that reach out of a room `room` ems wide.
fn beyond(pieces: &[Placed], room: f32) -> Vec<String> {
    pieces
        .iter()
        .map(|((x, _, wide, _), name)| (x + wide - room, name))
        .filter(|(over, _)| *over > NEAR / 2.0)
        .map(|(over, name)| {
            format!("There is no room for {name}: {over:.1} too wide.")
        })
        .collect()
}

/// Those of `pieces` that are words in a narrow and long column.
fn narrow(pieces: &[Placed]) -> Vec<String> {
    pieces
        .iter()
        .filter(|((_, _, wide, tall), name)| {
            name.starts_with('\u{201c}') && *wide < NARROW && *tall > LONG
        })
        .map(|((_, _, wide, tall), name)| {
            format!(
                "{name} runs down a column only {wide:.1} wide, {tall:.1} \
                 tall."
            )
        })
        .collect()
}

/// How all that is under the last line across `pieces` leans on that, if it
/// does: it has less room over it than under it, down to the edge, which is
/// `around` below their foot, `tall` ems down.
fn leaning(pieces: &[Placed], (tall, around): (f32, f32)) -> Vec<String> {
    let line = pieces
        .iter()
        .filter(|((_, _, wide, tall), name)| name == "the line" && wide > tall)
        .map(|((_, y, _, tall), _)| y + tall)
        .fold(f32::NEG_INFINITY, f32::max);
    let under = || {
        pieces
            .iter()
            .filter(|(frame, _)| frame.1 >= line)
    };
    let over = under()
        .map(|(frame, _)| frame.1 - line)
        .fold(f32::INFINITY, f32::min);
    let foot = under()
        .map(|(frame, _)| frame.1 + frame.3)
        .fold(0.0, f32::max);
    let below = tall - foot + around;
    (over.is_finite() && over < LEAN * below)
        .then(|| {
            format!(
                "What is under the line has {over:.1} free above it and \
                 {below:.1} below it, to the edge of the bubble: it leans on \
                 the line."
            )
        })
        .into_iter()
        .collect()
}

/// That all there is under the last line across `pieces` is a few words, if
/// so: the line has them look like more than they are.
fn ruled(pieces: &[Placed]) -> Vec<String> {
    let line = pieces
        .iter()
        .filter(|((_, _, wide, tall), name)| name == "the line" && wide > tall)
        .map(|((_, y, _, tall), _)| y + tall)
        .fold(f32::NEG_INFINITY, f32::max);
    let under: Vec<&Placed> = pieces
        .iter()
        .filter(|((_, y, _, tall), _)| *y >= line && *tall > 0.0)
        .collect();
    let tall: f32 = under
        .iter()
        .map(|(frame, _)| frame.3)
        .sum();
    let words = under
        .iter()
        .all(|(_, name)| !seen(name));
    (line.is_finite() && words && tall < FEW)
        .then(|| {
            "The line sets off no more than a few words, which look lost \
             under it. Such words stand right under the title, as its \
             subtitle, or go; and the line goes."
                .to_owned()
        })
        .into_iter()
        .collect()
}

/// That the title and the control among `pieces` stand at the two edges of a
/// room `room` ems wide, and all that is under them is narrow and in its
/// middle, if so: two arrangements in one.
fn torn(pieces: &[Placed], room: f32) -> Vec<String> {
    let head = pieces
        .iter()
        .find(|((.., tall), name)| {
            (name == BUTTON || name == PICKER) && *tall < ROW
        });
    let foot = head.map_or(f32::INFINITY, |(frame, _)| frame.1 + frame.3);
    let under = || {
        pieces
            .iter()
            .filter(|(frame, name)| {
                frame.1 >= foot && frame.3 > 0.0 && name != "the line"
            })
    };
    let left = under()
        .map(|(frame, _)| frame.0)
        .fold(room, f32::min);
    let right = under()
        .map(|(frame, _)| frame.0 + frame.2)
        .fold(0.0, f32::max);
    let least = LOST * room;
    (right > left && left > least && room - right > least)
        .then(|| {
            "The title and the control stand at the two edges, and all that \
             is under them in the middle: two arrangements in one, and the \
             most of it bare. Something small stands well in the title's own \
             row, before it: give it as \"beside\" and not among the parts. \
             With \"align\": \"middle\" the title and the button stand on the \
             same centre as it. Or have what is under them reach from edge to \
             edge."
                .to_owned()
        })
        .into_iter()
        .collect()
}

/// Those of the parts of `row` that are much shorter than the tallest, and
/// stand at its top with all the room left under them.
fn hung(row: &[Placed]) -> Vec<String> {
    let top = row
        .iter()
        .map(|(frame, _)| frame.1)
        .fold(f32::INFINITY, f32::min);
    let foot = row
        .iter()
        .map(|(frame, _)| frame.1 + frame.3)
        .fold(0.0, f32::max);
    row.iter()
        .filter(|((_, y, _, tall), _)| y - top < ONE && foot - y - tall > HUNG)
        .map(|((_, _, _, tall), name)| {
            format!(
                "What begins with {name} is {tall:.1} tall in a row of \
                 {:.1}, and stands at its top: does it look pushed up \
                 against what is above?",
                foot - top
            )
        })
        .collect()
}

/// Edges among `pieces` that nearly line up, neither one line nor plainly
/// two: at the left, of what does not stand in one middle, unless all of it is
/// on one centre, and at the top, of what stands side by side.
fn edges(pieces: &[Placed]) -> Vec<String> {
    let near = |one: f32, two: f32| {
        let apart = (one - two).abs();
        (ONE < apart && apart < NEAR).then_some(apart)
    };
    let same = |one: f32, two: f32| (one - two).abs() <= ONE;
    let plate = pieces
        .iter()
        .any(|(_, name)| name == TITLE);
    let pairs = pieces
        .iter()
        .enumerate()
        .flat_map(|(n, one)| {
            pieces[n + 1..]
                .iter()
                .map(move |two| (one, two))
        })
        .filter(|((_, one), (_, two))| one != two);
    pairs
        .filter_map(|((one, name), (two, other))| {
            let middle = |frame: &Frame| frame.0 + frame.2 / 2.0;
            let half = |frame: &Frame| frame.1 + frame.3 / 2.0;
            let foot = |frame: &Frame| frame.1 + frame.3;
            let beside = one.0 + one.2 <= two.0 || two.0 + two.2 <= one.0;
            let level = one.1 < foot(two) && two.1 < foot(one);
            let lined = match beside && level {
                true => {
                    same(half(one), half(two)) || same(foot(one), foot(two))
                },
                false => same(middle(one), middle(two)),
            };
            let (apart, edge) = match (beside && level, beside || level) {
                (true, _) => (near(one.1, two.1)?, "tops"),
                (_, true) => return None,
                _ if plate => return None,
                _ => (near(one.0, two.0)?, "left edges"),
            };
            (!lined).then(|| {
                format!(
                    "The {edge} of {name} and {other} are {apart:.1} apart: \
                     neither in line nor plainly set off."
                )
            })
        })
        .collect()
}

/// `pieces` in bands from the top, those at one height in one: where each
/// begins and ends, and whether it is more than words or a line.
fn bands(pieces: &[Placed]) -> Vec<(f32, f32, bool)> {
    let mut sorted: Vec<&Placed> = pieces.iter().collect();
    sorted.sort_by(|((_, one, ..), _), ((_, two, ..), _)| one.total_cmp(two));
    sorted.into_iter().fold(
        Vec::new(),
        |mut bands, ((_, top, _, tall), name)| {
            let foot = top + tall;
            let drawn = seen(name);
            match bands.last_mut() {
                Some((_, last, also)) if *top < *last => {
                    *last = foot.max(*last);
                    *also |= drawn;
                },
                _ => bands.push((*top, foot, drawn)),
            }
            bands
        },
    )
}

/// Whether the piece called `name` is a picture.
fn seen(name: &str) -> bool {
    name.starts_with("the view") || name == "the drawing"
}

/// How what is first among `pieces`, the title and its button, stands off
/// from what is under it, if that is hardly more than parts of that stand
/// from one another, or less than it is tall where a picture follows. A button
/// under them all is no part of that.
fn apart(pieces: &[Placed]) -> Vec<String> {
    let own: Vec<Placed> = pieces
        .iter()
        .filter(|(_, name)| name != FOOT)
        .cloned()
        .collect();
    let bands = bands(&own);
    let gaps: Vec<f32> = bands
        .windows(2)
        .map(|pair| pair[1].0 - pair[0].1)
        .collect();
    let (Some(first), [head, next, ..]) = (gaps.first(), &bands[..]) else {
        return Vec::new();
    };
    let ruled = pieces
        .iter()
        .any(|(frame, name)| name == "the line" && frame.1 <= next.0 + ONE);
    let others = gaps[1..]
        .iter()
        .copied()
        .fold(0.0, f32::max);
    let tall = head.1 - head.0;
    let plate = pieces
        .iter()
        .any(|(_, name)| name == TITLE);
    let why = match (next.2, others > 0.0) {
        _ if ruled => None,
        (_, true) if *first < others * 1.3 => Some(format!(
            "and the parts of that up to {others:.1} from one another"
        )),
        (true, _) if !plate && *first < tall => Some(format!(
            "which is less than the {tall:.1} it is tall, and a picture \
             follows"
        )),
        _ => None,
    };
    let head = match plate {
        true => "The title is",
        false => "The line of the title and the button is",
    };
    why.into_iter()
        .map(|why| {
            format!(
                "{head} {first:.1} from what explains it, {why}: is it plain \
                 at a glance that these are two things?"
            )
        })
        .collect()
}

/// How `pieces`, but for the first, stand to one side of a room `room` ems
/// wide, if there are pictures among them.
fn uneven(pieces: &[Placed], room: f32) -> Vec<String> {
    let under = || pieces.iter().skip(1);
    let left = under()
        .map(|(frame, _)| frame.0)
        .fold(room, f32::min);
    let right = under()
        .map(|(frame, _)| frame.0 + frame.2)
        .fold(0.0, f32::max);
    let bare = ((left, "left"), (room - right, "right"));
    let ((one, _), (two, _)) = bare;
    let (free, side) = if one > two { bare.0 } else { bare.1 };
    let leans = (one - two).abs() > BARE * room;
    let drawn = under().any(|(_, name)| seen(name));
    (drawn && leans)
        .then(|| {
            format!(
                "All that is under the title leaves the {side} {:.0} % of \
                 the room empty.",
                100.0 * free / room
            )
        })
        .into_iter()
        .collect()
}

/// What `sheets` say of a tap: that it changes nothing one sees, or moves
/// much, or leaves the bubble too tall.
fn changes(sheets: &[Sheet]) -> Vec<String> {
    let tall = |sheet: &Sheet| sheet.laid.height;
    let first = sheets.first();
    let taller = first
        .into_iter()
        .flat_map(|first| {
            sheets[1..]
                .iter()
                .filter_map(|sheet| {
                    let more = (tall(sheet) - tall(first)) / sheet.em;
                    (more.abs() > GROWTH).then(|| {
                let way = if more > 0.0 { "taller" } else { "shorter" };
                let name = &sheet.name;
                format!(
                    "{name}, it is {:.1} {way}, and what stands under it \
                     moves.",
                    more.abs()
                )
            })
                })
        });
    let large = sheets
        .iter()
        .map(tall)
        .filter(|tall| *tall > SCREEN)
        .max_by(f32::total_cmp)
        .map(|tall| {
            format!(
                "It takes {:.0} % of the height of a screen.",
                100.0 * tall / (SCREEN / 0.75)
            )
        });
    taller.chain(large).collect()
}

/// That `applet` only asks yes or no where there is something to pick, if so:
/// its button changes one setting, which can be one of a few things.
fn pick(applet: &Applet) -> Option<String> {
    let controls = applet.controls();
    let control = controls.first()?;
    let (Look::Button, [_, there]) = (control.look, &control.states[..]) else {
        return None;
    };
    let [Value::Config(piece)] = &there.says[..] else {
        return None;
    };
    let name = piece.part().name();
    let ways: Vec<String> = piece
        .part()
        .choices()
        .iter()
        .map(Piece::told)
        .collect();
    (!ways.is_empty()).then(|| {
        format!(
            "Its button asks yes or no, and {name} can be any of \u{201c}{}\u{201d}: \
             with \"options\": [{{\"setting\": \"{name}\"}}] in place of the \
             button and the set, the user picks, and sees which one holds.",
            ways.join("\u{201d}, \u{201c}")
        )
    })
}

/// What to say of the words by the pictures of `applet` that are of one side
/// of the change each: that there are none, or that some are long.
fn labels(applet: &Applet) -> Vec<String> {
    let parts = untitled(&applet.parts);
    let whole = Group {
        parts: parts.clone(),
        ..Group::default()
    };
    let (sided, words) = beside(&Part::Group(whole));
    let brief = words
        .iter()
        .filter(|words| words.chars().count() <= BRIEF)
        .count();
    let bare = (sided.len() >= 2 && brief < 2).then(|| {
        "The pictures of before and after have no label each that tells them \
         apart: a word or two under each."
            .to_owned()
    });
    let long = labelling(&parts)
        .into_iter()
        .filter(|words| words.chars().count() > BRIEF)
        .map(|words| {
            format!(
                "\u{201c}{words}\u{201d} is long for a label by a picture: a \
                 word or two do."
            )
        });
    bare.into_iter()
        .chain(long)
        .collect()
}

/// `parts` without what stands right under the title, wherever that is.
fn untitled(parts: &[Part]) -> Vec<Part> {
    let titled = subtitle(parts).map_or(0, |_| TITLED);
    parts[titled..]
        .iter()
        .map(|part| match part {
            Part::Group(group) => Part::Group(Group {
                parts: untitled(&group.parts),
                ..group.clone()
            }),
            part => part.clone(),
        })
        .collect()
}

/// The sides of the change that `part` holds pictures of, and all its short
/// pieces of words.
fn beside(part: &Part) -> (BTreeSet<u16>, Vec<String>) {
    let own = match part {
        Part::Shows(view) => (sided(view).into_iter().collect(), Vec::new()),
        Part::Label(label) => (BTreeSet::new(), vec![label.words.clone()]),
        Part::Text(blocks) => (
            BTreeSet::new(),
            vec![
                blocks
                    .iter()
                    .map(Block::plain)
                    .collect(),
            ],
        ),
        _ => (BTreeSet::new(), Vec::new()),
    };
    part.parts()
        .into_iter()
        .map(beside)
        .fold(own, |(mut sides, mut words), (more, others)| {
            words.extend(others);
            sides.extend(more);
            (sides, words)
        })
}

/// The one side of the change that `view` is a picture of, if it is of one,
/// and does not tell of it in words.
fn sided(view: &View) -> Option<u16> {
    let told = matches!(view.facet, Some(Facet::Time | Facet::Words));
    match view.sight {
        Sight::State(n) if !view.words && !told => Some(n),
        _ => None,
    }
}

/// The labels among `parts` that stand with a picture of one side of the
/// change, in the same column.
fn labelling(parts: &[Part]) -> Vec<String> {
    let sided = parts
        .iter()
        .any(|part| matches!(part, Part::Shows(view) if sided(view).is_some()));
    let own = parts
        .iter()
        .filter_map(|part| match part {
            Part::Label(label) if sided => Some(label.words.clone()),
            _ => None,
        });
    let within = parts
        .iter()
        .flat_map(|part| match part {
            Part::Each(states) => states
                .iter()
                .flat_map(|parts| labelling(parts))
                .collect(),
            Part::Group(group) => labelling(&group.parts),
            _ => Vec::new(),
        });
    own.chain(within).collect()
}

#[cfg(test)]
mod test {
    use super::*;

    use serde_json::json;
    use stepanova_core::applet::Label;
    use stepanova_core::profile::Profile;

    use crate::bubble::test::DEVICE;
    use crate::bubble::test::served;
    use crate::jobs::Job;

    /// What is measured of a bubble that has `parts` under its title, and its
    /// pictures.
    fn looked(parts: serde_json::Value) -> (String, Vec<Vec<u8>>) {
        arranged(json!({ "parts": parts }))
    }

    /// The same of one that has `more` than a title and a button.
    fn arranged(more: serde_json::Value) -> (String, Vec<Vec<u8>>) {
        let (_dir, service, _) = served();
        let mut args = json!({
            "set": [{ "setting": "time zone", "to": "Europe/Paris" }],
            "title": "On Paris time", "button": "Keep",
        });
        let given = more.as_object().cloned();
        args.as_object_mut()
            .unwrap()
            .extend(given.unwrap());
        let asker = (DEVICE, DocID::new([6; 16]));
        let applet = service
            .composed(&args, asker, &Job::begun(None))
            .unwrap();
        let things = service.things(&applet, DEVICE);
        let sheets = service
            .sheets(&applet, &things)
            .unwrap();
        let told = measured(&applet, &sheets);
        let pictures = sheets
            .into_iter()
            .map(|sheet| sheet.picture);
        (told, pictures.collect())
    }

    #[test]
    fn a_bubble_is_seen_before_the_tap_and_after() {
        let (told, pictures) = looked(json!([{ "view": "time zone" }]));
        let [is, then] = &pictures[..] else {
            panic!("two pictures: {told}");
        };
        let sizes = [is, then].map(|picture| {
            let sheet = Pixmap::decode_png(picture).unwrap();
            (
                sheet.width(),
                sheet
                    .pixels()
                    .iter()
                    .any(|p| p.red() < 9),
            )
        });
        assert_eq!(
            sizes,
            [(1_420, true); 2],
            "with the ground around it"
        );
        assert_ne!(is, then, "the tap shows");
        assert!(
            told.contains("- the view of Time zone: 0.0, "),
            "{told}"
        );
    }

    #[test]
    fn a_long_bubble_is_shown_smaller_and_one_too_long_refused() {
        let (_dir, service, _) = served();
        let long = |words: usize| Applet {
            parts: vec![Part::Label(Label {
                words: "word ".repeat(words),
                strong: false,
                quiet: false,
                size: 100,
            })],
            ..Applet::default()
        };
        let sheet = |words| {
            let things = Things::default();
            service.sheet(String::new(), &long(words), &things)
        };
        let tall = |words| {
            let sheet = sheet(words).unwrap();
            Pixmap::decode_png(&sheet.picture)
                .unwrap()
                .height()
        };
        assert!(tall(100) < 600);
        assert_eq!(tall(2_000), SEEN as u32, "made smaller");
        let refused = sheet(20_000).err().unwrap();
        assert!(
            refused
                .to_string()
                .contains("too long"),
            "{refused}"
        );
    }

    #[test]
    fn what_an_eye_passes_over_is_told_and_nothing_else() {
        let side = |as_: &str| json!({ "view": "time zone", "as": as_ });
        let labelled = |label: &str, side: serde_json::Value| {
            json!({ "align": "middle",
                    "column": [side, { "label": label }] })
        };
        let two = |one: &str, two: &str| {
            json!({ "gap": 6, "align": "end",
                "row": [
                    labelled(one, side("before")),
                    labelled(two, side("after")),
                ] })
        };
        let told = |parts| looked(parts).0;
        let good = told(json!([{ "space": 3.5 }, two("Now", "Locked")]));
        assert!(good.contains("Nothing to remark on"), "{good}");
        let close = told(json!([two("Now", "Locked")]));
        assert!(
            close.contains("the button is 1.3 from"),
            "{close}"
        );
        let ruled = |space: f32| {
            let space = json!({ "space": space });
            told(json!([{ "line": true }, space, two("Now", "Locked")]))
        };
        assert!(ruled(4.0).contains("Nothing to remark on"));
        let leaning = ruled(1.5);
        assert!(
            leaning.contains("it leans on the line"),
            "{leaning}"
        );
        assert!(!leaning.contains("the button is"), "{leaning}");
        let plain = json!({ "row": [side("before"), side("after")] });
        let plain = told(json!([{ "space": 3.5 }, plain]));
        assert!(plain.contains("have no label each"), "{plain}");
        let long = "It turns as you turn the tablet";
        let wordy = told(json!([{ "space": 3.5 }, two(long, "Locked")]));
        assert!(wordy.contains("is long for a label"), "{wordy}");
        let aside = json!({ "row": [side("now")] });
        let aside = told(json!([{ "space": 3.5 }, aside]));
        assert!(aside.contains("leaves the right"), "{aside}");
        let tall = json!({ "column": [side("now"), side("now")] });
        let row = |align: &str| {
            let row = json!([{ "line": true },
                { "row": [tall, "Words."], "align": align }]);
            told(row).contains("stands at its top")
        };
        assert!(row("start") && !row("middle"));
        let uneven = json!({ "gap": 0, "pad": 0.4, "column": ["Words."] });
        let uneven = told(json!([side("now"), uneven, "More words."]));
        assert!(uneven.contains("are 0.4 apart"), "{uneven}");
    }

    #[test]
    fn two_arrangements_in_one_bubble_are_remarked_on() {
        let small = json!({ "view": "time zone", "align": "middle" });
        let parts = json!([{ "space": 3 }, small]);
        let told = |more| arranged(more).0;
        let torn = "two arrangements in one";
        let edges = told(json!({ "parts": parts }));
        assert_eq!(edges.matches(torn).count(), 1, "{edges}");
        let spread = json!({ "row": [small, small, small] });
        [
            json!({ "parts": parts, "align": "middle" }),
            json!({ "beside": { "view": "time zone" } }),
            json!({ "parts": [{ "space": 3 }, spread] }),
        ]
        .into_iter()
        .for_each(|more| {
            let told = told(more);
            assert!(!told.contains(torn), "{told}");
        });
        let plate = told(json!({ "parts": parts, "align": "middle" }));
        assert!(plate.contains("Nothing to remark on"), "{plate}");
    }

    #[test]
    fn a_line_over_no_more_than_a_few_words_is_remarked_on() {
        let told = |under: serde_json::Value| {
            let line = json!({ "line": true });
            let space = json!({ "space": 4 });
            let parts = json!([{ "space": 2.5 }, line, space, under]);
            let subtitle = json!({ "view": "all" });
            arranged(json!({ "subtitle": subtitle, "parts": parts })).0
        };
        let sets = "sets off no more than a few words";
        let words = told(json!({ "view": "all", "in": "words" }));
        assert!(words.contains(sets), "{words}");
        let more = told(json!("Words of the answer. ".repeat(20)));
        let drawn = told(json!({ "view": "all" }));
        [more, drawn]
            .iter()
            .for_each(|told| assert!(!told.contains(sets), "{told}"));
    }

    #[test]
    fn a_button_where_there_is_something_to_pick_is_remarked_on() {
        let (_dir, service, _) = served();
        let asker = (DEVICE, DocID::new([6; 16]));
        let told = |args: serde_json::Value| {
            let applet = service
                .composed(&args, asker, &Job::begun(None))
                .unwrap();
            let things = service.things(&applet, DEVICE);
            let sheets = service
                .sheets(&applet, &things)
                .unwrap();
            measured(&applet, &sheets)
        };
        let sleep = json!({ "setting": "Sleep after", "to": "5 min" });
        let clock = json!({ "setting": "Clock", "to": "12 h" });
        let zone = json!({ "setting": "Time zone", "to": "Europe/Paris" });
        let button = |sets: &[&serde_json::Value]| {
            let views: Vec<serde_json::Value> = sets
                .iter()
                .map(|set| json!({ "view": set["setting"] }))
                .collect();
            told(json!({
                "title": "Evenings", "button": "Set", "set": sets,
                "subtitle": { "before": "A long line of words" },
                "parts": views,
            }))
        };
        let one = button(&[&sleep]);
        assert!(one.contains("Sleep after can be any of"), "{one}");
        assert!(
            one.contains("5 min\u{201d}, \u{201c}20 min"),
            "{one}"
        );
        assert!(!one.contains("long for a label"), "{one}");
        [
            button(&[&sleep, &clock]),
            button(&[&zone]),
            told(json!({ "options": [{ "setting": "Sleep after" }] })),
        ]
        .iter()
        .for_each(|told| assert!(!told.contains("yes or no"), "{told}"));
    }

    #[test]
    fn a_bubble_is_as_large_as_the_answers_it_would_stand_under() {
        let (_dir, service, _) = served();
        let args = json!({
            "title": "Larger", "button": "Enlarge",
            "set": [{ "setting": "text of answers", "to": "large" }],
            "parts": [{ "view": "text" }],
        });
        let asker = (DEVICE, DocID::new([6; 16]));
        let applet = service
            .composed(&args, asker, &Job::begun(None))
            .unwrap();
        let things = service.things(&applet, DEVICE);
        let sheets = service
            .sheets(&applet, &things)
            .unwrap();
        let sizes: Vec<f32> = sheets
            .iter()
            .map(|sheet| sheet.em)
            .collect();
        let answers = Profile::default().settings.answers;
        assert_eq!(sizes, [em(answers), em(Size::Large)]);
    }
}
