//! # Hand Module
//!
//! A hand that does whatever comes to mind to one note: writes, marks and
//! rubs out, copies what it lassoes and pastes it, as a link or not, stacks,
//! reshapes, looks from elsewhere, and undoes. Whatever that is, the panel,
//! painted anew only where the note says to, shows the note as it would be
//! painted whole, and as one opened anew would be; the journal makes the same
//! document; and what is undone and done again is as it was.

use super::*;

use std::thread;

use crate::sync::trial::Dice;
use crate::sync::trial::seeds;

/* CONSTANTS */

/// How wide and tall the part of the panel looked at is.
const WIDE: i32 = 400;
/// How many strokes a note has at most, for more to be copied.
const MANY: usize = 30;
/// How many things a hand does.
const LONG: usize = 50;

const COLORS: [Color; 4] = [
    Color::Black,
    Color::Blue,
    Color::Yellow,
    Color::Grey,
];
const WIDTHS: [Width; 3] = [Width::Thin, Width::Medium, Width::Thick];
const ACTS: [Act; 4] = [Act::Raise, Act::Lower, Act::Top, Act::Bottom];

/* STRUCTURES */

/// A note, what the panel shows of it, what its journal makes, the images
/// the store has, and all that was done.
struct Hand {
    images: HashMap<Hash, Option<Pixmap>>,
    done: Vec<String>,
    shown: Vec<u32>,
    dice: Dice,
    note: Note,
    kept: Doc,
}

/* IMPLEMENTATIONS */

impl Hand {
    fn new(seed: u64) -> Self {
        let note = Note::default();
        Self {
            done: vec![format!("hand {seed}")],
            kept: Doc::new(Body::Canvas),
            shown: painted(&note),
            images: HashMap::new(),
            dice: Dice::new(seed),
            note,
        }
    }

    /// Does one thing, and checks what must hold.
    fn turn(&mut self) {
        let glyph = self.dice.pick(&self.note.tops());
        let deed = self.dice.roll(18);
        if (13..=16).contains(&deed) {
            let lifted = self.note.lift();
            self.shows(lifted);
        }
        let area = match (deed, glyph) {
            (6..=8, _) => self.rub(),
            (9, _) => self.erase(),
            (10..=11, _) => self.paste(),
            (12, _) => self.picture(),
            (13, Some(id)) => {
                let act = self.dice.pick(&ACTS).unwrap();
                self.done
                    .push(format!("{act:?} {id:?}"));
                self.note.restack(id, act)
            },
            (14, Some(id)) => {
                let links = self.dice.roll(2) == 0;
                self.done
                    .push(format!("links {id:?}: {links}"));
                self.note
                    .relink(id, links)
                    .unwrap_or_default()
            },
            (15, Some(id)) => {
                let shape = self.stroke();
                self.done
                    .push(format!("reshapes {id:?}"));
                self.note
                    .reshape(id, &shape)
                    .unwrap_or_default()
            },
            (16, Some(id)) => {
                self.done
                    .push(format!("removes {id:?}"));
                self.note.remove(&[id])
            },
            (17, _) => self.look(),
            (4..=5, _) => self.undo(),
            _ => self.write(),
        };
        self.shows(area);
    }

    fn point(&mut self) -> Point {
        let mut at = || self.dice.roll(WIDE as usize) as i32;
        Point::new(at(), at())
    }

    /// Ink, or a highlight, through some points.
    fn stroke(&mut self) -> Stroke {
        let color = self.dice.pick(&COLORS).unwrap();
        let width = self.dice.pick(&WIDTHS).unwrap();
        let mark = match self.dice.roll(3) {
            0 => Mark::highlight(width, color),
            _ => Mark::ink(width, color),
        };
        let mut ink = Ink::new(mark, self.note.view());
        (0..2 + self.dice.roll(3)).for_each(|_| {
            let sensor = self.dice.roll(4096) as i32;
            ink.push(self.point(), sensor);
        });
        ink.glyph().unwrap()
    }

    /// Writes: the screen shows the ink itself, but where it is to settle.
    fn write(&mut self) -> Area {
        let stroke = self.stroke();
        let wet = Shape::of(&stroke, &self.note.view()).bounds;
        self.done
            .push(format!("writes in {wet:?}"));
        let dry = self.note.add(stroke);
        let again = self.note.redo();
        assert_eq!(again, Area::default(), "nothing to do again");
        dry.expect("written").join(wet)
    }

    /// Goes over some points with the eraser that takes only what it goes
    /// over, and may lift it.
    fn rub(&mut self) -> Area {
        let way: Vec<Point> = (0..3)
            .map(|_| self.point())
            .collect();
        let lifts = self.dice.roll(3) > 0;
        self.done
            .push(format!("rubs {way:?}, lifts: {lifts}"));
        let area = way
            .windows(2)
            .map(|to| {
                self.note
                    .rub((to[0], to[1]), REACH, &[])
            })
            .fold(Area::default(), Area::join);
        if lifts {
            self.shows(area);
            self.done.push("lifts".into());
            return self.note.lift();
        }
        area
    }

    fn erase(&mut self) -> Area {
        let at = self.point();
        self.done
            .push(format!("erases at {at:?}"));
        self.note.erase(at, REACH, &[])
    }

    /// Copies what lies between two points, or links to it, and pastes that
    /// somewhere, in some size.
    fn paste(&mut self) -> Area {
        let view = self.note.view();
        let [a, b, to] = [(); 3].map(|()| self.point());
        let min = Point::new(a.x.min(b.x), a.y.min(b.y));
        let max = Point::new(a.x.max(b.x) + 1, a.y.max(b.y) + 1);
        let shape = geom::Shape::Rect(geom::Rect {
            min: view.sp(min),
            max: view.sp(max),
        });
        if self.note.len() > MANY {
            return self.undo();
        }
        let (owner, kids) = self.note.chosen(&shape);
        let links = self.dice.roll(2) == 0;
        let times = 1 + self.dice.roll(3) as u32;
        self.done.push(format!(
            "pastes {kids:?} by {times}/2, links: {links}"
        ));
        let taken = (&shape, kids.as_slice());
        let from = source("Note");
        capture::capture(
            self.note.doc(),
            (owner, None),
            taken,
            &from,
            links,
        )
        .map_or(Area::default(), |entry| {
            let place = Place::new(times, 2, view.sp(to)).unwrap();
            let pasted = self.note.paste(&entry, place);
            pasted.expect("pasted")
        })
    }

    /// Pastes an image, unlike any before.
    fn picture(&mut self) -> Area {
        let [from, by] = [(); 2].map(|()| self.point());
        let to = (from.x + 20 + by.x / 2, from.y + 20 + by.y / 2);
        let from = (from.x, from.y);
        let n = self.done.len();
        let png = Hash::of(&n.to_le_bytes());
        self.done
            .push(format!("pastes a picture, {from:?} to {to:?}"));
        let around = &[from, (to.0, from.1), to, (from.0, to.1)];
        let level = (n * 40) as u8;
        let image = (png, level);
        let area = pictured(&mut self.note, (from, to), around, image, (1, 1));
        self.images
            .extend(self.note.images.clone());
        area
    }

    /// Looks from elsewhere: all is painted anew.
    fn look(&mut self) -> Area {
        let zoom = self
            .dice
            .pick(&[50, 80, 100, 150, 400])
            .unwrap();
        let by = self.point();
        let view = zoomed(zoom).shift(by.x / 2, by.y / 2);
        self.done
            .push(format!("looks at {zoom} %, moved by {by:?}"));
        self.note.look(view);
        Area::sized(0, 0, WIDE, WIDE)
    }

    /// Undoes some of what was done, and may do it again: all is as it was.
    fn undo(&mut self) -> Area {
        let lifted = self.note.lift();
        self.shows(lifted);
        let before = self.note.doc().tree();
        let steps = self
            .dice
            .roll(1 + self.note.done.len());
        let again = self.dice.roll(3) > 0;
        self.done
            .push(format!("undoes {steps}, again: {again}"));
        let many = |step: fn(&mut Note) -> Area, note: &mut Note| {
            (0..steps)
                .map(|_| step(note))
                .fold(Area::default(), Area::join)
        };
        let area = many(Note::undo, &mut self.note);
        if !again {
            return area;
        }
        self.shows(area);
        let area = many(Note::redo, &mut self.note);
        assert_eq!(
            self.note.doc().tree(),
            before,
            "undone and done again"
        );
        area
    }

    /// Paints `area` of the panel anew, and checks that all of it shows the
    /// note then.
    fn shows(&mut self, area: Area) {
        developed(&mut self.note, &self.images);
        let whole = painted(&self.note);
        let odd: Vec<Point> = whole
            .iter()
            .zip(&self.shown)
            .zip(0..)
            .filter(|((a, b), _)| a != b)
            .map(|(_, n)| Point::new(n % WIDE, n / WIDE))
            .filter(|at| !area.contains(*at))
            .collect();
        assert!(
            odd.is_empty(),
            "{} pixels not painted, in {:?}",
            odd.len(),
            odd.iter()
                .map(|at| Area::around(at.x, at.y, 0))
                .fold(Area::default(), Area::join)
        );
        self.shown = whole;
        self.note
            .drain()
            .iter()
            .for_each(|edit| drop(self.kept.apply(edit).unwrap()));
        assert_eq!(self.kept.tree(), self.note.doc().tree(), "kept");
        if self.note.cuts.is_empty() {
            let doc = Doc::from(self.kept.tree(), self.kept.next()).unwrap();
            let mut anew = Note::open(doc, None);
            anew.look(self.note.view());
            developed(&mut anew, &self.images);
            assert!(painted(&anew) == self.shown, "as one opened anew");
        }
    }
}

impl Drop for Hand {
    fn drop(&mut self) {
        if thread::panicking() {
            println!("{}", self.done.join("\n"));
        }
    }
}

/// Gives `note` those of `images` it lacks, as the store does.
fn developed(note: &mut Note, images: &HashMap<Hash, Option<Pixmap>>) {
    note.missing()
        .into_iter()
        .for_each(|png| note.adopt(png, images[&png].clone()));
}

/// Has a hand made of `seed` do some things, then undo them all.
fn lived(seed: u64) {
    let mut hand = Hand::new(seed);
    (0..LONG).for_each(|_| hand.turn());
    while !hand.note.done.is_empty() {
        let area = hand.note.undo();
        hand.shows(area);
    }
    let blank = Doc::new(Body::Canvas).tree();
    assert_eq!(hand.note.doc().tree(), blank, "all undone");
}

#[test]
fn whatever_a_hand_does_shows_is_kept_and_undone() {
    (1..5).for_each(lived);
}

#[test]
#[ignore = "takes minutes: run it after changing how a note is drawn or edited"]
fn whatever_many_hands_do_shows_is_kept_and_undone() {
    seeds().for_each(lived);
}
